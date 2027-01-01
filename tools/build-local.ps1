[CmdletBinding()]
param(
    [string]$Version = "0.1.0-local",
    [string]$X86Distro = "bclinux21.10u5_x86_64_02",
    [string]$ArmDistro = "bclinux21.10u5_aarch64_01",
    [string]$HelmExe = "",
    [string]$AndroidGatewayUrl = "https://localhost:8787",
    [switch]$SkipWindows,
    [switch]$SkipWsl,
    [switch]$SkipQuality,
    [switch]$SkipDocker,
    [switch]$SkipAndroid,
    [switch]$SkipSmoke
)

$ErrorActionPreference = "Stop"
# wsl.exe and wslpath emit UTF-8, while Windows PowerShell 5.1 decodes native
# command output with the console code page (GBK on zh-CN hosts). Without this
# a repository path containing CJK characters turns into mojibake in WSL.
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = $utf8NoBom
[Console]::InputEncoding = $utf8NoBom
$OutputEncoding = $utf8NoBom
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$dist = Join-Path $root "dist\local"
$expectedDist = [IO.Path]::GetFullPath((Join-Path $root "dist\local"))

if (Test-Path -LiteralPath $dist) {
    $resolvedDist = (Resolve-Path -LiteralPath $dist).Path
    if ($resolvedDist -ne $expectedDist) {
        throw "Refusing to clean unexpected path: $resolvedDist"
    }
    Remove-Item -LiteralPath $resolvedDist -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $dist | Out-Null

function Write-Step([string]$Message) {
    Write-Host "==> $Message" -ForegroundColor Cyan
}

function Stage-Common([string]$Stage) {
    New-Item -ItemType Directory -Force -Path (Join-Path $Stage "web") | Out-Null
    Copy-Item -Path (Join-Path $root "web\dist\*") -Destination (Join-Path $Stage "web") -Recurse -Force
    Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $Stage -Force
    Copy-Item -LiteralPath (Join-Path $root "LICENSE") -Destination $Stage -Force
    New-Item -ItemType Directory -Force -Path (Join-Path $Stage "systemd") | Out-Null
    Copy-Item -Path (Join-Path $root "deploy\systemd\ai-crt.service") -Destination (Join-Path $Stage "systemd") -Force
    Copy-Item -Path (Join-Path $root "deploy\systemd\ai-crt.env.example") -Destination (Join-Path $Stage "systemd") -Force
}

function Wsl-Path([string]$Distro, [string]$WindowsPath) {
    $portablePath = $WindowsPath.Replace("\", "/")
    $converted = & wsl.exe -d $Distro -- wslpath -a -u $portablePath
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($converted)) {
        throw "wslpath failed for $Distro and $WindowsPath"
    }
    return ($converted | Select-Object -First 1).Trim()
}

$cargoBin = Join-Path $HOME ".cargo\bin"
$env:Path = "$cargoBin;$env:Path"

Write-Step "Build web assets"
Push-Location (Join-Path $root "web")
try {
    npm ci --no-audit --no-fund
    if ($LASTEXITCODE -ne 0) {
        throw "npm ci failed"
    }
    npm run build
    if ($LASTEXITCODE -ne 0) {
        throw "web build failed"
    }
    npm test
    if ($LASTEXITCODE -ne 0) {
        throw "web tests failed"
    }
} finally {
    Pop-Location
}

if (-not $SkipQuality) {
    Write-Step "Run Rust quality gates"
    Push-Location $root
    try {
        cargo fmt --all -- --check
        if ($LASTEXITCODE -ne 0) {
            throw "cargo fmt check failed"
        }
        cargo clippy --workspace --all-targets --locked -- -D warnings
        if ($LASTEXITCODE -ne 0) {
            throw "cargo clippy failed"
        }
        cargo test --workspace --all-targets --locked
        if ($LASTEXITCODE -ne 0) {
            throw "cargo test failed"
        }
    } finally {
        Pop-Location
    }
}

$artifacts = @()

if (-not $SkipWindows) {
    Write-Step "Build Windows x86_64 release binary"
    Push-Location $root
    try {
        cargo build --locked --release -p ai-crt
        if ($LASTEXITCODE -ne 0) {
            throw "Windows release build failed"
        }
    } finally {
        Pop-Location
    }
    $name = "ai-crt_${Version}_windows_x86_64"
    $stage = Join-Path $dist $name
    Stage-Common $stage
    Copy-Item -LiteralPath (Join-Path $root "target\release\ai-crt.exe") -Destination $stage -Force
    $archive = Join-Path $dist "$name.zip"
    Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $archive -Force
    $artifacts += $archive
}

if (-not $SkipWsl) {
    $targets = @(
        @{ Distro = $X86Distro; Arch = "x86_64"; Cache = "/opt/ai-crt-target-x86-01" },
        @{ Distro = $ArmDistro; Arch = "aarch64"; Cache = "/opt/ai-crt-target-aarch64" }
    )
    foreach ($target in $targets) {
        Write-Step "Build Linux $($target.Arch) release binary in $($target.Distro)"
        $linuxRoot = Wsl-Path $target.Distro $root
        $profileOverrides = if ($target.Arch -eq "aarch64") {
            " export CARGO_PROFILE_RELEASE_LTO=false; export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16;"
        } else {
            ""
        }
        $command = ". `"`$HOME/.cargo/env`"; cd `"$linuxRoot`"; export CARGO_TARGET_DIR=`"$($target.Cache)`";$profileOverrides cargo build --locked --release -p ai-crt"
        & wsl.exe -d $target.Distro -- bash -lc $command
        if ($LASTEXITCODE -ne 0) {
            throw "WSL build failed for $($target.Distro)"
        }
        $name = "ai-crt_${Version}_linux_$($target.Arch)"
        $stage = Join-Path $dist $name
        Stage-Common $stage
        $linuxStage = Wsl-Path $target.Distro $stage
        & wsl.exe -d $target.Distro -- install -m 0755 "$($target.Cache)/release/ai-crt" "$linuxStage/ai-crt"
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to copy Linux binary for $($target.Arch)"
        }
        $permissionCommand = "find `"$linuxStage`" -type d -exec chmod 0755 {} +; find `"$linuxStage`" -type f -exec chmod 0644 {} +; chmod 0755 `"$linuxStage/ai-crt`""
        & wsl.exe -d $target.Distro -- bash -lc $permissionCommand
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to normalize Linux file permissions for $($target.Arch)"
        }
        $archive = Join-Path $dist "$name.tar.gz"
        $linuxDist = Wsl-Path $target.Distro $dist
        $linuxArchive = Wsl-Path $target.Distro $archive
        & wsl.exe -d $target.Distro -- tar -C $linuxDist -czf $linuxArchive $name
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to create archive $archive"
        }
        $artifacts += $archive

        # Build .deb and .rpm packages when the tooling is present in the distro.
        $packageVersion = ($Version -replace '[^0-9A-Za-z.]', '.')
        $packageCommand = "cd `"$linuxRoot`"; if command -v dpkg-deb >/dev/null 2>&1; then bash packaging/linux/build-deb.sh `"$packageVersion`" `"$($target.Arch)`" `"$linuxStage`" `"$linuxDist`" || exit 1; fi; if command -v rpmbuild >/dev/null 2>&1; then bash packaging/linux/build-rpm.sh `"$packageVersion`" `"$($target.Arch)`" `"$linuxStage`" `"$linuxDist`" || exit 1; fi"
        & wsl.exe -d $target.Distro -- bash -lc $packageCommand
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to build Linux packages for $($target.Arch)"
        }
        $packageArtifacts = Get-ChildItem -LiteralPath $dist -File |
            Where-Object { $_.Name -match "^ai-crt_.*_linux_$($target.Arch)\.(deb|rpm)$" }
        foreach ($package in $packageArtifacts) {
            $artifacts += $package.FullName
        }
    }
}

$helm = $null
$helmInWsl = $false
if ($HelmExe) {
    $helm = $HelmExe
} elseif (Get-Command helm -ErrorAction SilentlyContinue) {
    $helm = (Get-Command helm).Source
} else {
    # wsl.exe may write unrelated diagnostics to stderr (for example an
    # rtnetlink warning); with ErrorActionPreference=Stop that would throw
    # before the exit code can be checked.
    $previousErrorAction = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        $wslHelm = & wsl.exe -d $ArmDistro -- bash -lc "command -v helm" 2>$null
        $helmProbeExit = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previousErrorAction
    }
    if ($helmProbeExit -eq 0 -and -not [string]::IsNullOrWhiteSpace($wslHelm)) {
        $helmInWsl = $true
    }
}
if ($helm -and (Test-Path -LiteralPath $helm)) {
    Write-Step "Package Helm chart"
    & $helm package (Join-Path $root "deploy\helm\ai-crt") --destination $dist
    if ($LASTEXITCODE -ne 0) {
        throw "Helm package failed"
    }
    $artifacts += (Get-ChildItem -LiteralPath $dist -Filter "ai-crt-*.tgz" | Select-Object -ExpandProperty FullName)
} elseif ($helmInWsl) {
    Write-Step "Package Helm chart with $ArmDistro"
    $linuxChart = Wsl-Path $ArmDistro (Join-Path $root "deploy\helm\ai-crt")
    $linuxDist = Wsl-Path $ArmDistro $dist
    & wsl.exe -d $ArmDistro -- helm package $linuxChart --destination $linuxDist
    if ($LASTEXITCODE -ne 0) {
        throw "Helm package failed in $ArmDistro"
    }
    $artifacts += (Get-ChildItem -LiteralPath $dist -Filter "ai-crt-*.tgz" | Select-Object -ExpandProperty FullName)
} else {
    throw "Helm executable was not found on Windows or in $ArmDistro"
}

if (-not $SkipDocker) {
    Write-Step "Build and export Linux amd64 OCI image"
    $linuxRoot = Wsl-Path $X86Distro $root
    $imageTag = "ai-crt:${Version}-linux-amd64"
    $dockerArchive = Join-Path $dist "ai-crt_${Version}_linux_amd64.docker.tar.gz"
    $linuxArchive = Wsl-Path $X86Distro $dockerArchive
    $dockerCommand = "set -o pipefail; cd `"$linuxRoot`" && docker build -t `"$imageTag`" -f deploy/docker/Dockerfile . && docker save `"$imageTag`" | gzip -c > `"$linuxArchive`""
    & wsl.exe -d $X86Distro -- bash -lc $dockerCommand
    if ($LASTEXITCODE -ne 0) {
        throw "Docker image build or export failed in $X86Distro"
    }
    $artifacts += $dockerArchive
}

if (-not $SkipAndroid) {
    $androidSdk = if ($env:ANDROID_HOME) {
        $env:ANDROID_HOME
    } elseif (Test-Path -LiteralPath "F:\Tools\android-sdk") {
        "F:\Tools\android-sdk"
    } else {
        $null
    }
    $jdkHome = if ($env:JAVA_HOME) {
        $env:JAVA_HOME
    } else {
        Get-ChildItem -Path (Join-Path $env:TEMP "ai-crt-jdk-17\jdk-*") -Directory -ErrorAction SilentlyContinue |
            Select-Object -First 1 -ExpandProperty FullName
    }
    $gradleExe = if ($env:GRADLE_EXE) {
        $env:GRADLE_EXE
    } else {
        Get-ChildItem -Path (Join-Path $env:TEMP "ai-crt-gradle-8.9\gradle-*\bin\gradle.bat") -File -ErrorAction SilentlyContinue |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if ($androidSdk -and $jdkHome -and $gradleExe) {
        Write-Step "Build Android debug APK"
        $previousJavaHome = $env:JAVA_HOME
        $previousAndroidHome = $env:ANDROID_HOME
        $previousAndroidSdkRoot = $env:ANDROID_SDK_ROOT
        $previousPath = $env:Path
        $env:JAVA_HOME = $jdkHome
        $env:ANDROID_HOME = $androidSdk
        $env:ANDROID_SDK_ROOT = $androidSdk
        $env:Path = "$jdkHome\bin;$androidSdk\platform-tools;$previousPath"
        $versionMatch = [regex]::Match($Version, '^(\d+)\.(\d+)\.(\d+)')
        $androidVersionCode = if ($versionMatch.Success) {
            ([int]$versionMatch.Groups[1].Value * 10000) +
            ([int]$versionMatch.Groups[2].Value * 100) +
            [int]$versionMatch.Groups[3].Value
        } else {
            1
        }
        if ($androidVersionCode -lt 1) {
            $androidVersionCode = 1
        }
        try {
            & $gradleExe -p (Join-Path $root "mobile\android") assembleDebug `
                "-PaiCrtGatewayUrl=$AndroidGatewayUrl" `
                "-PaiCrtVersionName=$Version" `
                "-PaiCrtVersionCode=$androidVersionCode" `
                --no-daemon
            if ($LASTEXITCODE -ne 0) {
                throw "Android debug APK build failed"
            }
        } finally {
            $env:JAVA_HOME = $previousJavaHome
            $env:ANDROID_HOME = $previousAndroidHome
            $env:ANDROID_SDK_ROOT = $previousAndroidSdkRoot
            $env:Path = $previousPath
        }
        $sourceApk = Get-ChildItem -LiteralPath (Join-Path $root "mobile\android\app\build\outputs\apk\debug") -Filter "*.apk" |
            Select-Object -First 1 -ExpandProperty FullName
        $androidArtifact = Join-Path $dist "ai-crt_${Version}_android_universal_debug.apk"
        Copy-Item -LiteralPath $sourceApk -Destination $androidArtifact -Force
        $apkanalyzer = Join-Path $androidSdk "cmdline-tools\latest\bin\apkanalyzer.bat"
        if (-not (Test-Path -LiteralPath $apkanalyzer)) {
            throw "apkanalyzer was not found at $apkanalyzer"
        }
        $verifyApk = Join-Path $env:TEMP ("ai-crt-apk-verify-" + [guid]::NewGuid().ToString("N") + ".apk")
        try {
            Copy-Item -LiteralPath $androidArtifact -Destination $verifyApk -Force
            $oldJavaHome = $env:JAVA_HOME
            $oldPath = $env:Path
            $env:JAVA_HOME = $jdkHome
            $env:Path = "$jdkHome\bin;$oldPath"
            try {
                $applicationId = & $apkanalyzer manifest application-id $verifyApk
                $dexPackages = (& $apkanalyzer dex packages $verifyApk) -join "`n"
                if ($LASTEXITCODE -ne 0 -or $applicationId.Trim() -ne "io.aicrt.app") {
                    throw "Android APK application id verification failed"
                }
                if ($dexPackages -notmatch "io\.aicrt\.app\.MainActivity" -or
                    $dexPackages -notmatch "io\.aicrt\.app\.AndroidDownloadBridge") {
                    throw "Android APK is missing required Kotlin classes"
                }
            } finally {
                $env:JAVA_HOME = $oldJavaHome
                $env:Path = $oldPath
            }
        } finally {
            Remove-Item -LiteralPath $verifyApk -Force -ErrorAction SilentlyContinue
        }
        $artifacts += $androidArtifact
    } else {
        Write-Warning "Android SDK, JDK 17, or Gradle 8.9 was not found; APK was not produced"
    }
}

if (-not $SkipWindows -and -not $SkipSmoke) {
    Write-Step "Run packaged binary smoke tests"
    $listener = [System.Net.Sockets.TcpListener]::new(
        [System.Net.IPAddress]::Loopback,
        0
    )
    $listener.Start()
    $smokePort = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
    $listener.Stop()
    $smokeDir = Join-Path $root ("target\release-smoke-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $smokeDir | Out-Null
    $knownHostsPath = Join-Path $smokeDir "known_hosts.json"
    $knownHostsDocument = [ordered]@{
        schema = 1
        hosts = @(
            [ordered]@{
                host = "known-host.invalid"
                port = 2222
                fingerprint = "storedfingerprint"
                recorded_unix = 0
            }
        )
    } | ConvertTo-Json -Depth 5
    # Windows PowerShell's -Encoding UTF8 writes a BOM, which strict JSON
    # parsers reject; write UTF-8 without BOM instead.
    [IO.File]::WriteAllText($knownHostsPath, $knownHostsDocument, $utf8NoBom)
    $previousToken = $env:AI_CRT_AUTH_TOKEN
    $env:AI_CRT_AUTH_TOKEN = $null
    $smokeProcess = Start-Process -FilePath (Join-Path $root "target\release\ai-crt.exe") `
        -ArgumentList @(
            "serve",
            "--bind", "127.0.0.1:$smokePort",
            "--web-root", (Join-Path $root "web\dist"),
            "--profile-store", (Join-Path $smokeDir "profiles.json"),
            "--known-hosts", $knownHostsPath
        ) `
        -WindowStyle Hidden `
        -PassThru `
        -RedirectStandardOutput (Join-Path $smokeDir "server.out.log") `
        -RedirectStandardError (Join-Path $smokeDir "server.err.log")
    try {
        $baseUrl = "http://127.0.0.1:$smokePort"
        $ready = $false
        for ($attempt = 0; $attempt -lt 40; $attempt++) {
            try {
                if ((Invoke-RestMethod "$baseUrl/api/v1/health" -TimeoutSec 1).status -eq "ok") {
                    $ready = $true
                    break
                }
            } catch {
                Start-Sleep -Milliseconds 200
            }
        }
        if (-not $ready) {
            throw "Packaged gateway did not become ready"
        }
        node (Join-Path $root "tools\ws-smoke.mjs") "$baseUrl/api/v1/ws/terminal"
        if ($LASTEXITCODE -ne 0) {
            throw "Demo WebSocket smoke test failed"
        }
        node (Join-Path $root "tools\telnet-ws-smoke.mjs") "$baseUrl/api/v1/ws/terminal"
        if ($LASTEXITCODE -ne 0) {
            throw "Telnet WebSocket smoke test failed"
        }
        node (Join-Path $root "tools\hostkey-smoke.mjs") "$baseUrl/api/v1/ws/terminal"
        if ($LASTEXITCODE -ne 0) {
            throw "Known-host WebSocket smoke test failed"
        }
        node (Join-Path $root "tools\ui-smoke.mjs") "$baseUrl/"
        if ($LASTEXITCODE -ne 0) {
            throw "Browser UI smoke test failed"
        }
    } finally {
        if ($smokeProcess -and -not $smokeProcess.HasExited) {
            Stop-Process -Id $smokeProcess.Id
        }
        $env:AI_CRT_AUTH_TOKEN = $previousToken
    }
}

$manifestArtifacts = foreach ($artifact in $artifacts) {
    $file = Get-Item -LiteralPath $artifact
    [ordered]@{
        name = $file.Name
        size = $file.Length
        sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash.ToLowerInvariant()
    }
}

$manifest = [ordered]@{
    schema = 1
    product = "ai-crt"
    version = $Version
    generated_at_utc = [DateTime]::UtcNow.ToString("o")
    artifacts = @($manifestArtifacts)
}
$manifestPath = Join-Path $dist "release-manifest.json"
[IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 6), $utf8NoBom)

# Auto-update feed (latest.json) consumed by `ai-crt update check`, the gateway
# /api/v1/update endpoint and the web update banner.
$nodeExe = (Get-Command node -ErrorAction SilentlyContinue).Source
if ($nodeExe) {
    & $nodeExe (Join-Path $root "tools\release-manifest.mjs") $dist --version $Version --tag "v$Version" --repo "lucky95270/ai-crt"
    if ($LASTEXITCODE -ne 0) {
        throw "release-manifest.mjs failed"
    }
} else {
    Write-Warning "node was not found; latest.json update feed was not generated"
}

Get-ChildItem -LiteralPath $dist -File |
    Where-Object Name -ne "SHA256SUMS" |
    Sort-Object Name |
    ForEach-Object {
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash.ToLowerInvariant()
        "$hash  $($_.Name)"
    } |
    Set-Content -LiteralPath (Join-Path $dist "SHA256SUMS") -Encoding ASCII

Write-Step "Local release bundle is ready: $dist"
Get-ChildItem -LiteralPath $dist -File | Sort-Object Name | Select-Object Name, Length
