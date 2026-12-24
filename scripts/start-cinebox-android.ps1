$ErrorActionPreference = "Stop"

# Repository root: this script lives in scripts\.
$repoRoot = Split-Path -Parent $PSScriptRoot
$logPath = Join-Path $env:LOCALAPPDATA "Cinebox\android-launcher.log"
$appId = "io.github.dexsper.cinebox.debug"
$triple = "x86_64-linux-android"
$apiLevel = 26
$bootTimeoutSeconds = 180

function Write-LauncherLog {
    param([string]$Message)

    try {
        $logDir = Split-Path -Parent $logPath
        if (-not (Test-Path -LiteralPath $logDir)) {
            New-Item -ItemType Directory -Path $logDir -Force | Out-Null
        }
        $entry = "{0} {1}" -f (Get-Date -Format "yyyy-MM-dd HH:mm:ss"), $Message
        Add-Content -LiteralPath $logPath -Value $entry
    } catch {
        # Logging must never break launch.
    }
}

function Resolve-AndroidSdk {
    foreach ($candidate in @($env:ANDROID_HOME, $env:ANDROID_SDK_ROOT)) {
        if ($candidate -and (Test-Path -LiteralPath $candidate)) {
            return $candidate
        }
    }
    throw "ANDROID_HOME is not set. Install the Android SDK and set ANDROID_HOME."
}

function Resolve-Ndk {
    param([Parameter(Mandatory = $true)][string]$SdkRoot)

    $candidates = @()
    foreach ($candidate in @($env:ANDROID_NDK_HOME, $env:NDK_HOME)) {
        if ($candidate) {
            $candidates += $candidate
        }
    }
    $ndkRoot = Join-Path $SdkRoot "ndk"
    if (Test-Path -LiteralPath $ndkRoot) {
        $candidates += @(Get-ChildItem -LiteralPath $ndkRoot -Directory |
            Sort-Object Name -Descending |
            ForEach-Object { $_.FullName })
    }

    # NDK r28 on Windows has no libclang.dll, which rquickjs-sys bindgen needs.
    foreach ($ndk in $candidates) {
        $libclang = Join-Path $ndk "toolchains\llvm\prebuilt\windows-x86_64\bin\libclang.dll"
        if (Test-Path -LiteralPath $libclang -PathType Leaf) {
            return $ndk
        }
    }
    throw "No Android NDK with libclang.dll was found. Install NDK r29+ (for example, ndk;30.0.16138531)."
}

function Resolve-Avd {
    param([Parameter(Mandatory = $true)][string]$Emulator)

    $avds = @(& $Emulator -list-avds | Where-Object { $_.Trim() })
    if ($avds.Count -eq 0) {
        throw "No Android virtual devices found. Create one in Android Studio Device Manager."
    }
    if ($env:CINEBOX_AVD -and ($avds -contains $env:CINEBOX_AVD)) {
        return $env:CINEBOX_AVD
    }
    if ($avds -contains "Pixel_10a") {
        return "Pixel_10a"
    }
    return $avds[0]
}

function Get-OnlineEmulator {
    param([Parameter(Mandatory = $true)][string]$Adb)

    foreach ($line in @(& $Adb devices)) {
        if ($line -match '^(emulator-\d+)\s+device(\s|$)') {
            return $Matches[1]
        }
    }
    return $null
}

function Wait-EmulatorBooted {
    param(
        [Parameter(Mandatory = $true)][string]$Adb,
        [Parameter(Mandatory = $true)][string]$Serial,
        [int]$TimeoutSeconds = 180
    )

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ($true) {
        $boot = (& $Adb -s $Serial shell getprop sys.boot_completed 2>$null | Out-String).Trim()
        if ($boot -eq "1") {
            return
        }
        if ((Get-Date) -ge $deadline) {
            throw "Android emulator $Serial did not finish booting within $TimeoutSeconds seconds."
        }
        Start-Sleep -Seconds 2
    }
}

$exitCode = 0

try {
    # 1. Resolve the tools before touching the emulator or the build.
    foreach ($tool in @("cargo", "cargo-ndk")) {
        if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
            throw "$tool was not found on PATH. Install: cargo install cargo-ndk --locked"
        }
    }
    if (-not $env:JAVA_HOME -and -not (Get-Command java -ErrorAction SilentlyContinue)) {
        throw "JAVA_HOME is not set and java was not found on PATH."
    }

    $sdkRoot = Resolve-AndroidSdk
    $adb = Join-Path $sdkRoot "platform-tools\adb.exe"
    $emulator = Join-Path $sdkRoot "emulator\emulator.exe"
    $gradlew = Join-Path $repoRoot "android\gradlew.bat"
    foreach ($path in @($adb, $emulator, $gradlew)) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            throw "Required file not found: $path"
        }
    }

    $ndk = Resolve-Ndk -SdkRoot $sdkRoot
    $prebuilt = Join-Path $ndk "toolchains\llvm\prebuilt\windows-x86_64"
    $clangLib = Join-Path $prebuilt "lib\clang"
    $clangDir = @(Get-ChildItem -LiteralPath $clangLib -Directory |
        Sort-Object { try { [int]$_.Name } catch { 0 } } -Descending |
        Select-Object -First 1)
    if ($clangDir.Count -eq 0) {
        throw "No clang resource directory found under $clangLib."
    }

    # 2. Point bindgen at NDK clang and its resource headers.
    $sysroot = Join-Path $prebuilt "sysroot"
    $clangInclude = Join-Path $clangDir[0].FullName "include"
    $sysForward = $sysroot.Replace("\", "/")
    $clangForward = $clangInclude.Replace("\", "/")
    $env:ANDROID_NDK_HOME = $ndk
    $env:NDK_HOME = $ndk
    $env:LIBCLANG_PATH = Join-Path $prebuilt "bin"
    $bindgenArgs = "--target=$triple$apiLevel --sysroot=$sysForward -I$sysForward/usr/include/x86_64-linux-android -isystem $clangForward"
    [Environment]::SetEnvironmentVariable("BINDGEN_EXTRA_CLANG_ARGS_$triple", $bindgenArgs, "Process")

    # 3. Reuse a running emulator or start the default AVD.
    $serial = Get-OnlineEmulator -Adb $adb
    if (-not $serial) {
        $avd = Resolve-Avd -Emulator $emulator
        Write-LauncherLog "Starting emulator AVD $avd."
        Start-Process -FilePath $emulator -ArgumentList @("-avd", $avd, "-no-boot-anim") | Out-Null

        $deadline = (Get-Date).AddSeconds($bootTimeoutSeconds)
        while (-not $serial) {
            $serial = Get-OnlineEmulator -Adb $adb
            if ($serial) {
                break
            }
            if ((Get-Date) -ge $deadline) {
                throw "Android emulator did not connect within $bootTimeoutSeconds seconds."
            }
            Start-Sleep -Seconds 2
        }
    }
    Write-LauncherLog "Using emulator $serial."
    Wait-EmulatorBooted -Adb $adb -Serial $serial -TimeoutSeconds $bootTimeoutSeconds

    # 4. Build only the emulator ABI and stage it with the APK assets.
    Set-Location -LiteralPath $repoRoot
    Write-LauncherLog "Building $triple release library."
    & cargo ndk -t x86_64 --platform $apiLevel build -p cinebox-android --release --locked
    if ($LASTEXITCODE -ne 0) {
        throw "cargo ndk exited with code $LASTEXITCODE."
    }

    $builtLib = Join-Path $repoRoot "target\$triple\release\libcinebox_android.so"
    if (-not (Test-Path -LiteralPath $builtLib -PathType Leaf)) {
        throw "Built library not found: $builtLib"
    }
    $jniDir = Join-Path $repoRoot "android\app\src\main\jniLibs\x86_64"
    New-Item -ItemType Directory -Path $jniDir -Force | Out-Null
    Copy-Item -LiteralPath $builtLib -Destination (Join-Path $jniDir "libcinebox_android.so") -Force

    $fontSource = Join-Path $repoRoot "cinebox\assets\fonts"
    $fontDest = Join-Path $repoRoot "android\app\src\main\assets\fonts"
    if (Test-Path -LiteralPath $fontSource -PathType Container) {
        New-Item -ItemType Directory -Path $fontDest -Force | Out-Null
        Get-ChildItem -LiteralPath $fontSource -File | Where-Object {
            @(".ttf", ".otf") -contains $_.Extension.ToLowerInvariant() -or $_.Name -eq "license.txt"
        } | ForEach-Object {
            Copy-Item -LiteralPath $_.FullName -Destination $fontDest -Force
        }
    }

    Write-LauncherLog "Packaging debug APK."
    Push-Location (Join-Path $repoRoot "android")
    try {
        & $gradlew --no-daemon assembleDebug
        if ($LASTEXITCODE -ne 0) {
            throw "Gradle assembleDebug exited with code $LASTEXITCODE."
        }
    } finally {
        Pop-Location
    }

    $apk = Join-Path $repoRoot "android\app\build\outputs\apk\debug\app-debug.apk"
    if (-not (Test-Path -LiteralPath $apk -PathType Leaf)) {
        throw "APK not found: $apk"
    }

    # 5. Install and launch on the emulator; it stays running for testing.
    Write-LauncherLog "Installing $apk on $serial."
    & $adb -s $serial install -r $apk
    if ($LASTEXITCODE -ne 0) {
        throw "adb install exited with code $LASTEXITCODE."
    }
    & $adb -s $serial shell monkey -p $appId -c android.intent.category.LAUNCHER 1 | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to launch $appId on $serial."
    }
    Write-LauncherLog "Cinebox $appId launched on $serial."
} catch {
    Write-LauncherLog "Launch failed: $($_.Exception.Message)"
    throw
}

exit $exitCode
