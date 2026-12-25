package io.retrace.android

import androidx.core.content.FileProvider

/**
 * Dedicated [FileProvider] subclass scoped exclusively to `cacheDir/retrace_exports/`
 * so [Retrace.shareByEmail] and [Retrace.share] work out of the box without colliding with
 * a host application's own [FileProvider].
 */
class RetraceFileProvider : FileProvider()
