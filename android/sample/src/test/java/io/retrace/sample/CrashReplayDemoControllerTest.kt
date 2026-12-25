package io.retrace.sample

import io.retrace.android.ExportResult
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class CrashReplayDemoControllerTest {
    @get:Rule
    val tempFolder = TemporaryFolder()

    private class InMemoryDemoStore(
        private var snapshot: CrashReplayDemoSnapshot = CrashReplayDemoSnapshot(),
    ) : CrashReplayDemoStore {
        override fun load(): CrashReplayDemoSnapshot = snapshot
        override fun save(snapshot: CrashReplayDemoSnapshot) {
            this.snapshot = snapshot
        }
    }

    private fun createStagedReplay(
        name: String = "pending_crash_replay.mp4",
        payload: ByteArray = ByteArray(25_600) { (it % 127).toByte() },
    ): ExportResult {
        val stagedFile = File(tempFolder.root, name).apply { writeBytes(payload) }
        return ExportResult(
            file = stagedFile,
            frameCount = 42,
            touchCount = 5,
            durationMs = 12_340L,
            width = 360,
            height = 800,
            outputBytes = payload.size.toLong(),
            encodeElapsedMs = 135L,
        )
    }

    @Test
    fun `initial state starts idle and persists failure toggle across restarts`() {
        val store = InMemoryDemoStore()
        val preservedDir = tempFolder.newFolder("previews")
        val controller = CrashReplayDemoController(store, preservedDir, clock = { 1_700_000_000_000L })

        assertEquals(CrashReplayStatus.IDLE, controller.state.value.status)
        assertFalse(controller.state.value.simulateUploadFailure)
        assertNull(controller.state.value.lastRecord)

        controller.setSimulateUploadFailure(true)
        assertTrue(controller.state.value.simulateUploadFailure)

        // Simulate app restart with a fresh controller reading the same persisted store
        val restarted = CrashReplayDemoController(store, preservedDir, clock = { 1_700_000_010_000L })
        assertTrue(restarted.state.value.simulateUploadFailure)
        assertEquals(1, restarted.state.value.eventLog.size)
    }

    @Test
    fun `delivery succeeds when failure simulation is off and preserves copy after SDK deletes staged file`() {
        val store = InMemoryDemoStore()
        val preservedDir = tempFolder.newFolder("previews")
        val controller = CrashReplayDemoController(store, preservedDir, clock = { 1_700_000_000_000L })
        val staged = createStagedReplay()
        val originalBytes = staged.file.readBytes()

        controller.onStartupPendingCrashDetected()
        assertTrue(controller.state.value.isProcessingStartupCrash)

        // Returns normally -> Retrace will delete staged.file right after onCrashReplay returns
        controller.handleCrashReplay(staged)
        assertTrue(staged.file.delete())
        assertFalse(staged.file.exists())

        val state = controller.state.value
        assertEquals(CrashReplayStatus.DELIVERED, state.status)
        assertFalse(state.isProcessingStartupCrash)
        val record = state.lastRecord
        assertNotNull(record)
        assertEquals("MP4", record!!.format)
        assertEquals(25_600L, record.fileSizeBytes)
        assertEquals(42, record.frameCount)
        assertEquals(1, record.attemptCount)
        assertNull(record.lastErrorMessage)

        // Local demo copy remains intact for Preview / Share / Email
        val preserved = controller.resolvePreservedReplay()
        assertNotNull(preserved)
        assertTrue(preserved!!.file.isFile)
        assertEquals(originalBytes.size, preserved.file.readBytes().size)
        assertTrue(originalBytes.contentEquals(preserved.file.readBytes()))
    }

    @Test
    fun `failure simulation throws to preserve staged retry then succeeds on next launch when toggled off`() {
        val store = InMemoryDemoStore()
        val preservedDir = tempFolder.newFolder("previews")
        var nowMs = 1_700_000_000_000L
        val staged = createStagedReplay()

        // Launch 1 (before crash): enable failure simulation
        val launch1 = CrashReplayDemoController(store, preservedDir, clock = { nowMs })
        launch1.setSimulateUploadFailure(true)

        // Launch 2 (after crash): onCrashReplay throws so Retrace keeps staged file on disk
        nowMs += 5_000L
        val launch2 = CrashReplayDemoController(store, preservedDir, clock = { nowMs })
        try {
            launch2.handleCrashReplay(staged)
            fail("Expected SimulatedUploadFailureException when failure simulation is enabled")
        } catch (e: SimulatedUploadFailureException) {
            assertTrue(e.message!!.contains("attempt #1"))
        }

        assertEquals(CrashReplayStatus.PENDING_RETRY, launch2.state.value.status)
        assertEquals(1, launch2.state.value.lastRecord?.attemptCount)
        assertNotNull(launch2.state.value.lastRecord?.lastErrorMessage)
        assertTrue("Staged file must not be deleted by demo handler", staged.file.exists())

        // Developer flips toggle OFF before relaunching
        launch2.setSimulateUploadFailure(false)

        // Launch 3 (retry): same staged replay delivered again, now succeeds and auto-cleans
        nowMs += 10_000L
        val launch3 = CrashReplayDemoController(store, preservedDir, clock = { nowMs })
        assertEquals(CrashReplayStatus.PENDING_RETRY, launch3.state.value.status)
        assertFalse(launch3.state.value.simulateUploadFailure)

        launch3.handleCrashReplay(staged)
        assertTrue(staged.file.delete()) // simulate Retrace auto-acknowledge

        assertEquals(CrashReplayStatus.DELIVERED, launch3.state.value.status)
        assertEquals(2, launch3.state.value.lastRecord?.attemptCount)
        assertNull(launch3.state.value.lastRecord?.lastErrorMessage)
        assertNotNull(launch3.resolvePreservedReplay())

        // Launch 4 (new unrelated crash): attempt count resets back to 1
        nowMs += 20_000L
        val nextCrashStaged = createStagedReplay(name = "pending_crash_replay.webp")
        launch3.handleCrashReplay(nextCrashStaged)
        assertEquals(1, launch3.state.value.lastRecord?.attemptCount)
        assertEquals("WEBP", launch3.state.value.lastRecord?.format)
        assertEquals(1, preservedDir.listFiles()?.size)
    }

    @Test
    fun `startup crash without keyframes clears processing indicator cleanly`() {
        val store = InMemoryDemoStore()
        val preservedDir = tempFolder.newFolder("previews")
        val controller = CrashReplayDemoController(store, preservedDir, clock = { 1_700_000_000_000L })

        controller.onStartupPendingCrashDetected()
        assertTrue(controller.state.value.isProcessingStartupCrash)

        controller.onStartupCrashClearedWithoutFrames()
        assertFalse(controller.state.value.isProcessingStartupCrash)
        assertEquals(CrashReplayStatus.IDLE, controller.state.value.status)
    }

    @Test
    fun `resolvePreservedReplay returns null if preserved copy was removed`() {
        val store = InMemoryDemoStore()
        val preservedDir = tempFolder.newFolder("previews")
        val controller = CrashReplayDemoController(store, preservedDir, clock = { 1_700_000_000_000L })
        val staged = createStagedReplay()

        controller.handleCrashReplay(staged)
        val preserved = controller.resolvePreservedReplay()
        assertNotNull(preserved)
        assertTrue(preserved!!.file.delete())
        assertNull(controller.resolvePreservedReplay())
    }

    @Test
    fun `formatting helpers format size and duration cleanly`() {
        assertEquals("25.0 KB", CrashReplayDemoController.formatSizeKb(25_600L))
        assertEquals("12.3s", CrashReplayDemoController.formatDurationSec(12_340L))
    }
}
