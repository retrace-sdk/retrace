# Releasing Retrace & Syncing `retrace-sdk/retrace-ios`

Pushing a `v*` tag (for example, `v0.1.2`) to `retrace-sdk/retrace` triggers [`.github/workflows/release.yml`](../.github/workflows/release.yml), which:

1. Builds the Android release AAR and sample APK (and publishes to Maven Central when configured).
2. Builds `RetraceFFI-v<VERSION>.xcframework.zip` and its `.sha256` checksum on `macos-15`.
3. Generates SLSA Build Provenance attestations and creates the GitHub Release.
4. Runs `sync-retrace-ios` to synchronize `ios/Sources/Retrace`, `ios/Tests/RetraceTests`, `Package.swift` (`url` + `checksum`), and version references in `README.md` into [`retrace-sdk/retrace-ios`](https://github.com/retrace-sdk/retrace-ios), pushing to `main` and tagging `<VERSION>` (without the leading `v`, matching Swift Package Manager conventions).

## One-Time Secret Setup (`RETRACE_IOS_SYNC_TOKEN`)

To enable automatic SwiftPM sync on `v*` tag releases:

1. Create a **Fine-grained personal access token** (or GitHub App token) under the `retrace-sdk` owner:
   - **Repository access**: Only select repositories → `retrace-sdk/retrace-ios`
   - **Repository permissions**: **Contents: Read and write** (add **Pull requests: Read and write** only if branch protection requiring PRs is added to `retrace-sdk/retrace-ios` later)
2. In `retrace-sdk/retrace`, go to **Settings → Secrets and variables → Actions → New repository secret**:
   - **Name**: `RETRACE_IOS_SYNC_TOKEN`
   - **Secret**: `<token>`

If `RETRACE_IOS_SYNC_TOKEN` is not configured, the main release still succeeds: `sync-retrace-ios` logs a step summary with the exact secret setup and one-line manual fallback command, then exits cleanly.

## Manual Sync & Dry-Run Usage

### Local dry-run (no files modified, nothing pushed)

```bash
git clone https://github.com/retrace-sdk/retrace-ios.git /tmp/retrace-ios
gh release download v0.1.1 -R retrace-sdk/retrace -p 'RetraceFFI-v0.1.1.xcframework.zip.sha256' -O /tmp/RetraceFFI-v0.1.1.sha256

./scripts/sync-retrace-ios.sh \
  --version v0.1.1 \
  --checksum-file /tmp/RetraceFFI-v0.1.1.sha256 \
  --target /tmp/retrace-ios \
  --dry-run
```

Remove `--dry-run` to apply changes locally, inspect `git -C /tmp/retrace-ios diff`, commit, tag `<VERSION>`, and push.

### Manual GitHub Actions trigger (`workflow_dispatch`)

You can also run the **Release** workflow manually from the GitHub Actions UI (or `gh workflow run release.yml`) for any existing release tag:

```bash
# Preview only (works even without RETRACE_IOS_SYNC_TOKEN)
gh workflow run release.yml -f tag=v0.1.1 -f dry_run=true

# Apply sync & tag to retrace-sdk/retrace-ios (requires RETRACE_IOS_SYNC_TOKEN)
gh workflow run release.yml -f tag=v0.1.1 -f dry_run=false
```
