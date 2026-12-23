$ErrorActionPreference = "Stop"

# Repository root: this script lives in scripts\.
$repoRoot = Split-Path -Parent $PSScriptRoot
$composeFile = Join-Path $repoRoot "docker-compose.yaml"
$seedpipeHost = "127.0.0.1"
$seedpipePort = 7373
$seedpipeVolume = "seedpipe"
$logPath = Join-Path $env:LOCALAPPDATA "Cinebox\launcher.log"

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
        # Logging must never break launch or cleanup.
    }
}

function Invoke-DockerCompose {
    param([Parameter(Mandatory = $true)][string[]]$ComposeArguments)

    & docker compose -f $composeFile @ComposeArguments
    if ($LASTEXITCODE -ne 0) {
        throw "docker compose $($ComposeArguments -join ' ') exited with code $LASTEXITCODE."
    }
}

function Test-TcpPort {
    param(
        [Parameter(Mandatory = $true)][string]$ComputerName,
        [Parameter(Mandatory = $true)][int]$Port,
        [int]$TimeoutMs = 500
    )

    $client = New-Object System.Net.Sockets.TcpClient
    try {
        $connect = $client.ConnectAsync($ComputerName, $Port)
        if (-not $connect.Wait($TimeoutMs)) {
            return $false
        }
        return $client.Connected
    } catch {
        return $false
    } finally {
        $client.Close()
    }
}

function Wait-Seedpipe {
    param([int]$TimeoutSeconds = 30)

    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ($true) {
        if (Test-TcpPort -ComputerName $seedpipeHost -Port $seedpipePort) {
            return
        }
        if ((Get-Date) -ge $deadline) {
            throw "Seedpipe did not open ${seedpipeHost}:${seedpipePort} within $TimeoutSeconds seconds."
        }
        Start-Sleep -Milliseconds 500
    }
}

$exitCode = 0
$seedpipeStarted = $false

try {
    # 1. Resolve the Cinebox binary before touching Docker.
    $releaseExe = Join-Path $repoRoot "target\release\cinebox.exe"
    $debugExe   = Join-Path $repoRoot "target\debug\cinebox.exe"

    if (Test-Path -LiteralPath $releaseExe -PathType Leaf) {
        $cineboxExe = $releaseExe
    } elseif (Test-Path -LiteralPath $debugExe -PathType Leaf) {
        $cineboxExe = $debugExe
    } else {
        throw "cinebox.exe not found in target\release or target\debug. Run: cargo build --release"
    }

    if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
        throw "docker CLI was not found on PATH."
    }

    Set-Location -LiteralPath $repoRoot

    # 2. docker-compose.yaml declares the seedpipe volume as external.
    & docker volume create $seedpipeVolume | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to prepare the $seedpipeVolume Docker volume. Make sure Docker is running."
    }

    # 3. Start Seedpipe and wait for its HTTP port.
    Invoke-DockerCompose -ComposeArguments @("up", "-d")
    $seedpipeStarted = $true
    Wait-Seedpipe -TimeoutSeconds 30

    # 4. Run Cinebox and wait until the application closes.
    $cineboxDir = Split-Path -Parent $cineboxExe
    $process = Start-Process -FilePath $cineboxExe -WorkingDirectory $cineboxDir -PassThru -Wait
    $exitCode = $process.ExitCode
    if ($exitCode -ne 0) {
        Write-LauncherLog "Cinebox exited with code $exitCode."
    }
} catch {
    Write-LauncherLog "Launch failed: $($_.Exception.Message)"
    throw
} finally {
    # 5. Stop Seedpipe after Cinebox closes or if startup fails.
    if ($seedpipeStarted) {
        try {
            Invoke-DockerCompose -ComposeArguments @("stop")
        } catch {
            Write-LauncherLog "Failed to stop Seedpipe: $($_.Exception.Message)"
            Write-Warning "Failed to stop Seedpipe: $($_.Exception.Message)"
        }
    }
}

exit $exitCode
