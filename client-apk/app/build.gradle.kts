import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.exp
import kotlin.math.pow

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "com.cloudroom.android"
    compileSdk = 34
    defaultConfig {
        applicationId = "com.cloudroom.android"
        minSdk = 26
        targetSdk = 34
        versionCode = 7
        versionName = "0.1.10-android.1"
        buildConfigField("String", "DESKTOP_BASE", "\"dev/0.1.10 (ffce8dc)\"")
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    buildFeatures { compose = true; buildConfig = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("generated/soundAssets"))
    androidResources { noCompress += "wav" }
    packaging { resources.excludes += "/META-INF/{AL2.0,LGPL2.1}" }
    signingConfigs {
        create("distribution") {
            val signingFile = System.getenv("CLOUDROOM_KEYSTORE")
            if (!signingFile.isNullOrBlank()) {
                storeFile = file(signingFile)
                storePassword = System.getenv("CLOUDROOM_STORE_PASSWORD")
                keyAlias = System.getenv("CLOUDROOM_KEY_ALIAS")
                keyPassword = System.getenv("CLOUDROOM_KEY_PASSWORD")
            }
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = false
            if (!System.getenv("CLOUDROOM_KEYSTORE").isNullOrBlank()) {
                signingConfig = signingConfigs.getByName("distribution")
            }
        }
    }
}

val syncSounds by tasks.registering(Sync::class) {
    from(rootProject.file("../client/resources/sounds"))
    into(layout.buildDirectory.dir("generated/soundAssets/sounds"))
    include("**/*.wav", "**/pack.json")
}
val syncEmoji by tasks.registering(Sync::class) {
    from(rootProject.file("../client/assets"))
    into(layout.buildDirectory.dir("generated/emojiAssets"))
    include("emoji_profile/**/*.svg", "emoji_system/**/*.svg", "emoji_profile_custom/**/*.svg")
}
val syncAppIcon by tasks.registering(Sync::class) {
    from(rootProject.file("../client/assets/icon")) { include("cloudroom-icon.png"); rename("cloudroom-icon.png", "cloudroom_icon.png") }
    into(layout.buildDirectory.dir("generated/iconRes/drawable-nodpi"))
}
android.sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("generated/emojiAssets"))
android.sourceSets["main"].res.srcDir(layout.buildDirectory.dir("generated/iconRes"))
tasks.named("preBuild") { dependsOn(syncSounds, syncEmoji, syncAppIcon) }

dependencies {
    implementation(platform("androidx.compose:compose-bom:2024.06.00"))
    implementation("androidx.activity:activity-compose:1.9.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.3")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("com.caverock:androidsvg-aar:1.4")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.8.1")
    debugImplementation("androidx.compose.ui:ui-tooling")
    debugImplementation("androidx.tracing:tracing:1.2.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    testImplementation("com.squareup.okhttp3:mockwebserver:4.12.0")
    androidTestImplementation(platform("androidx.compose:compose-bom:2024.06.00"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test:runner:1.6.1")
    androidTestImplementation("androidx.test:core:1.6.1")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.6.1")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}


// Precompute the desktop distance low-pass for the four seat rows.
val spatialAssets = layout.buildDirectory.dir("generated/spatialAssets")
val prepareSpatialSounds by tasks.registering {
    val source = rootProject.file("../client/resources/sounds")
    inputs.dir(source)
    outputs.dir(spatialAssets)
    doLast {
        source.walkTopDown().filter { it.isFile && it.extension == "wav" && it.relativeTo(source).path.startsWith("Device_") }.forEach { wav ->
            val original = wav.readBytes()
            val input = ByteBuffer.wrap(original).order(ByteOrder.LITTLE_ENDIAN)
            require(String(original, 0, 4, Charsets.US_ASCII) == "RIFF") { "Invalid WAV: $wav" }
            var position = 12
            var rate = 0
            var channels = 0
            var dataStart = 0
            var dataSize = 0
            while (position + 8 <= original.size) {
                val name = String(original, position, 4, Charsets.US_ASCII)
                val size = input.getInt(position + 4)
                require(size >= 0 && position.toLong() + 8 + size <= original.size) { "Invalid WAV chunk: $wav" }
                if (name == "fmt ") {
                    require(input.getShort(position + 8).toInt() == 1 && input.getShort(position + 22).toInt() == 16) { "Spatial assets require PCM16: $wav" }
                    channels = input.getShort(position + 10).toInt()
                    rate = input.getInt(position + 12)
                }
                if (name == "data") { dataStart = position + 8; dataSize = size }
                position += 8 + size + (size and 1)
            }
            require(rate > 0 && channels > 0 && dataStart > 0) { "Missing WAV chunks: $wav" }
            for (row in 0..3) {
                val bytes = original.copyOf()
                val output = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
                val cutoff = (13000.0 * (8000.0 / 13000.0).pow(row / 3.0)).coerceAtMost(rate * .45)
                val coefficient = 1.0 - exp(-2.0 * Math.PI * cutoff / rate)
                val state = DoubleArray(channels)
                for (offset in 0 until dataSize step 2) {
                    val channel = offset / 2 % channels
                    val value = input.getShort(dataStart + offset).toDouble()
                    state[channel] += coefficient * (value - state[channel])
                    output.putShort(dataStart + offset, state[channel].toInt().coerceIn(-32768, 32767).toShort())
                }
                val target = spatialAssets.get().file("spatial/$row/${wav.relativeTo(source).invariantSeparatorsPath}").asFile
                target.parentFile.mkdirs()
                target.writeBytes(bytes)
            }
        }
    }
}
android.sourceSets["main"].assets.srcDir(spatialAssets)
tasks.named("preBuild") { dependsOn(prepareSpatialSounds) }
