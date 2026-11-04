chcp 65001 > $null
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot

if (-not $env:JAVA_HOME) {
    $studioJdk = Join-Path $env:ProgramFiles 'Android/Android Studio/jbr'
    if (Test-Path -LiteralPath "$studioJdk/bin/java.exe") { $env:JAVA_HOME = $studioJdk }
    else { throw 'Set JAVA_HOME to a JDK 17 installation.' }
}
if (-not $env:ANDROID_HOME) {
    $sdkPath = Join-Path $env:LOCALAPPDATA 'Android/Sdk'
    if (Test-Path -LiteralPath $sdkPath) { $env:ANDROID_HOME = $sdkPath }
    else { throw 'Set ANDROID_HOME to your Android SDK installation (platform 34 required).' }
}

Push-Location $projectRoot
try {
    & ./gradlew.bat :app:assembleDebug :app:testDebugUnitTest :app:lintDebug --console plain
    if ($LASTEXITCODE -ne 0) { throw 'Android build or validation failed.' }
    $releasePath = Join-Path $projectRoot 'release'
    New-Item -ItemType Directory -Path $releasePath -Force | Out-Null
    $apkMetadata = Get-Content -LiteralPath 'app/build/outputs/apk/debug/output-metadata.json' -Raw -Encoding utf8 | ConvertFrom-Json
    $apkVersion = $apkMetadata.elements[0].versionName
    $apkPath = Join-Path $releasePath "Cloudroom-Android-$apkVersion-debug.apk"
    Copy-Item -LiteralPath 'app/build/outputs/apk/debug/app-debug.apk' -Destination $apkPath -Force
    $hash = (Get-FileHash -LiteralPath $apkPath -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$apkPath.sha256", "$hash  $([IO.Path]::GetFileName($apkPath))`n", [Text.UTF8Encoding]::new($false))
    Write-Output "APK: $apkPath"
}
finally { Pop-Location }
