import com.vanniktech.maven.publish.AndroidSingleVariantLibrary

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
    id("com.vanniktech.maven.publish")
}

android {
    namespace = "io.retrace.android"
    compileSdk = 35

    defaultConfig {
        minSdk = 21
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
    buildFeatures {
        compose = true
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")

    // Optional Compose integration for Modifier.retraceMask()
    compileOnly(platform("androidx.compose:compose-bom:2025.04.00"))
    compileOnly("androidx.compose.ui:ui")
    compileOnly("androidx.compose.runtime:runtime")
}

val retraceVersion = providers.gradleProperty("retraceVersion")
    .orElse(providers.environmentVariable("RETRACE_VERSION"))
    .orElse("0.1.1")
    .get()

mavenPublishing {
    configure(
        AndroidSingleVariantLibrary(
            variant = "release",
            sourcesJar = true,
            publishJavadocJar = true,
        )
    )
    publishToMavenCentral(automaticRelease = true)
    if (providers.gradleProperty("signingInMemoryKey").isPresent ||
        providers.environmentVariable("ORG_GRADLE_PROJECT_signingInMemoryKey").isPresent
    ) {
        signAllPublications()
    }

    coordinates("io.github.retrace-sdk", "retrace-android", retraceVersion)

    pom {
        name.set("Retrace Android SDK")
        description.set(
            "Zero-infrastructure, crash-resilient Rust Flight Recorder for Android (API 21+). " +
                "Records the last 30–60s of UI into a 26 KB H.264 MP4 or 39 KB Animated WebP with in-RAM PII masking."
        )
        inceptionYear.set("2026")
        url.set("https://github.com/retrace-sdk/retrace")
        licenses {
            license {
                name.set("MIT License")
                url.set("https://opensource.org/licenses/MIT")
                distribution.set("repo")
            }
            license {
                name.set("Apache License, Version 2.0")
                url.set("https://www.apache.org/licenses/LICENSE-2.0.txt")
                distribution.set("repo")
            }
        }
        developers {
            developer {
                id.set("KimSungBeen")
                name.set("Sungbin Kim")
                url.set("https://github.com/KimSungBeen")
            }
        }
        scm {
            url.set("https://github.com/retrace-sdk/retrace")
            connection.set("scm:git:git://github.com/retrace-sdk/retrace.git")
            developerConnection.set("scm:git:ssh://git@github.com/retrace-sdk/retrace.git")
        }
    }
}
