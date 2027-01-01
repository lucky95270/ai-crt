[CmdletBinding()]
param(
    [string]$Version = "0.2.1",
    [string]$X86Distro = "bclinux21.10u5_x86_64_02",
    [string]$ArmDistro = "bclinux21.10u5_aarch64_01",
    [string]$HelmExe = "",
    [string]$AndroidGatewayUrl = "https://localhost:8787",
    [string]$RdpAgentVersion = "0.2.0",
    [string]$RdpAgentExe = "",
    [string]$NsisExe = "",
    [string]$LinuxRdpAgentX64 = "",
    [string]$LinuxRdpAgentArm64 = "",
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
# Artifact names follow the international release naming standard:
#   ai-crt-v<version>-<platform>-<arch>[-variant].<ext>
$prefix = "ai-crt-v${Version}"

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

function Stage-Web([string]$Stage) {
    New-Item -ItemType Directory -Force -Path (Join-Path $Stage "web") | Out-Null
    Copy-Item -Path (Join-Path $root "web\dist\*") -Destination (Join-Path $Stage "web") -Recurse -Force
    Copy-Item -LiteralPath (Join-Path $root "README.md") -Destination $Stage -Force
    Copy-Item -LiteralPath (Join-Path $root "LICENSE") -Destination $Stage -Force
}

function Stage-LinuxExtras([string]$Stage) {
    New-Item -ItemType Directory -Force -Path (Join-Path $Stage "systemd"), (Join-Path $Stage "desktop"), (Join-Path $Stage "icons") | Out-Null
    Copy-Item -Path (Join-Path $root "deploy\systemd\ai-crt.service") -Destination (Join-Path $Stage "systemd") -Force
    Copy-Item -Path (Join-Path $root "deploy\systemd\ai-crt.env.example") -Destination (Join-Path $Stage "systemd") -Force
    Copy-Item -Path (Join-Path $root "deploy\desktop\ai-crt.desktop") -Destination (Join-Path $Stage "desktop") -Force
    Copy-Item -Path (Join-Path $root "deploy\desktop\start-ai-crt.sh") -Destination (Join-Path $Stage "desktop") -Force
    foreach ($icon in @("icon-192.png", "icon-512.png", "icon.svg")) {
        Copy-Item -LiteralPath (Join-Path $root "web\public\$icon") -Destination (Join-Path $Stage "icons") -Force
    }
}

function Wsl-Path([string]$Distro, [string]$WindowsPath) {
    $portablePath = $WindowsPath.Replace("\", "/")
    $converted = & wsl.exe -d $Distro -- wslpath -a -u $portablePath
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($converted)) {
        throw "wslpath failed for $Distro and $WindowsPath"
    }
    return ($converted | Select-Object -First 1).Trim()
}

function Resolve-WindowsRdpAgent {
    if ($RdpAgentExe -and (Test-Path -LiteralPath $RdpAgentExe)) {
        return (Resolve-Path -LiteralPath $RdpAgentExe).Path
    }
    if ($env:AI_CRT_RDP_AGENT -and (Test-Path -LiteralPath $env:AI_CRT_RDP_AGENT)) {
        return (Resolve-Path -LiteralPath $env:AI_CRT_RDP_AGENT).Path
    }
    $installed = Join-Path $root "target\rdp-agent\bin\ironrdp-agent.exe"
    if (Test-Path -LiteralPath $installed) {
        return $installed
    }
    Write-Step "Install ironrdp-agent $RdpAgentVersion into target\rdp-agent"
    Push-Location $root
    try {
        & cargo install ironrdp-agent --version $RdpAgentVersion --locked --root target\rdp-agent
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $installed)) {
            throw "ironrdp-agent could not be installed; pass -RdpAgentExe <path>"
        }
    } finally {
        Pop-Location
    }
    return $installed
}

function Resolve-LinuxRdpAgent([string]$Distro, [string]$Arch, [string]$Explicit) {
    if ($Explicit -and (Test-Path -LiteralPath $Explicit)) {
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    $cacheRoot = "/opt/ai-crt-rdp-agent-$Arch"
    $cached = & wsl.exe -d $Distro -- bash -lc "test -x $cacheRoot/bin/ironrdp-agent && echo $cacheRoot/bin/ironrdp-agent"
    if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($cached)) {
        return ($cached | Select-Object -First 1).Trim()
    }
    if ($Arch -eq "aarch64") {
        Write-Warning "No cached Linux aarch64 ironrdp-agent; pass -LinuxRdpAgentArm64 <path> to bundle one. Continuing without it."
        return $null
    }
    Write-Step "Install ironrdp-agent $RdpAgentVersion in $Distro (cached in $cacheRoot)"
    $command = ". `"`$HOME/.cargo/env`"; cargo install ironrdp-agent --version $RdpAgentVersion --locked --root $cacheRoot"
    & wsl.exe -d $Distro -- bash -lc $command
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "ironrdp-agent could not be built in $Distro; pass -LinuxRdpAgentX64 <path>. Continuing without it."
        return $null
    }
    return "$cacheRoot/bin/ironrdp-agent"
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

# Web PWA bundle (headless server web root; also embedded in every binary bundle).
$webStage = Join-Path $dist "$prefix-web-universal-pwa"
New-Item -ItemType Directory -Force -Path $webStage | Out-Null
Copy-Item -Path (Join-Path $root "web\dist\*") -Destination $webStage -Recurse -Force
$webArchive = Join-Path $dist "$prefix-web-universal-pwa.tar.gz"
& "$env:SystemRoot\System32\tar.exe" -C $webStage -czf $webArchive .
if ($LASTEXITCODE -ne 0) {
    throw "Failed to create $webArchive"
}
Remove-Item -LiteralPath $webStage -Recurse -Force
$artifacts += $webArchive

if (-not $SkipWindows) {
    Write-Step "Build Windows x86_64 release bundle"
    $agentExe = Resolve-WindowsRdpAgent
    Push-Location $root
    try {
        cargo build --locked --release -p ai-crt --features gui
        if ($LASTEXITCODE -ne 0) {
            throw "Windows release build failed"
        }
    } finally {
        Pop-Location
    }
    $name = "$prefix-windows-x86_64"
    $stage = Join-Path $dist $name
    Stage-Web $stage
    Copy-Item -LiteralPath (Join-Path $root "target\release\ai-crt.exe") -Destination $stage -Force
    Copy-Item -LiteralPath (Join-Path $root "target\release\ai-crt-gui.exe") -Destination (Join-Path $stage "AI CRT.exe") -Force
    Copy-Item -LiteralPath $agentExe -Destination (Join-Path $stage "ironrdp-agent.exe") -Force
    Copy-Item -LiteralPath (Join-Path $root "deploy\desktop\ai-crt-desktop.cmd") -Destination $stage -Force
    Copy-Item -LiteralPath (Join-Path $root "deploy\desktop\ai-crt-serve.cmd") -Destination $stage -Force
    $archive = Join-Path $dist "$name.zip"
    Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $archive -Force
    $artifacts += $archive

    $nsis = if ($NsisExe -and (Test-Path -LiteralPath $NsisExe)) { $NsisExe }
        elseif ($env:NSIS_EXE -and (Test-Path -LiteralPath $env:NSIS_EXE)) { $env:NSIS_EXE }
        elseif (Test-Path -LiteralPath "C:\Program Files (x86)\NSIS\makensis.exe") { "C:\Program Files (x86)\NSIS\makensis.exe" }
        else { $null }
    if ($nsis) {
        $setupOut = Join-Path $dist "$name-setup.exe"
        Copy-Item -LiteralPath (Join-Path $root "packaging\windows\ai-crt.nsi") -Destination (Join-Path $stage "ai-crt.nsi") -Force
        Push-Location $stage
        try {
            & $nsis "/DVERSION=$Version" "/DOUTFILE=$setupOut" "ai-crt.nsi" | Out-Null
            if ($LASTEXITCODE -ne 0) { throw "NSIS installer build failed" }
        } finally {
            Pop-Location
            Remove-Item -LiteralPath (Join-Path $stage "ai-crt.nsi") -Force -ErrorAction SilentlyContinue
        }
        $artifacts += $setupOut
    } else {
        Write-Warning "makensis was not found; Windows setup.exe installer was not produced (pass -NsisExe)"
    }
}

if (-not $SkipWsl) {
    $targets = @(
        @{ Distro = $X86Distro; Arch = "x86_64"; Cache = "/opt/ai-crt-target-x86-01"; Agent = $LinuxRdpAgentX64 },
        @{ Distro = $ArmDistro; Arch = "aarch64"; Cache = "/opt/ai-crt-target-aarch64"; Agent = $LinuxRdpAgentArm64 }
    )
    foreach ($target in $targets) {
        Write-Step "Build Linux $($target.Arch) release bundle in $($target.Distro)"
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
        $name = "$prefix-linux-$($target.Arch)"
        $stage = Join-Path $dist $name
        Stage-Web $stage
        Stage-LinuxExtras $stage
        $linuxStage = Wsl-Path $target.Distro $stage
        & wsl.exe -d $target.Distro -- install -m 0755 "$($target.Cache)/release/ai-crt" "$linuxStage/ai-crt"
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to copy Linux binary for $($target.Arch)"
        }
        $linuxAgent = Resolve-LinuxRdpAgent $target.Distro $target.Arch $target.Agent
        if ($linuxAgent -and $linuxAgent.StartsWith("/")) {
            & wsl.exe -d $target.Distro -- install -m 0755 "$linuxAgent" "$linuxStage/ironrdp-agent"
            if ($LASTEXITCODE -ne 0) {
                throw "Failed to copy ironrdp-agent for $($target.Arch)"
            }
        } elseif ($linuxAgent -and (Test-Path -LiteralPath $linuxAgent)) {
            Copy-Item -LiteralPath $linuxAgent -Destination (Join-Path $stage "ironrdp-agent") -Force
            & wsl.exe -d $target.Distro -- chmod 0755 "$linuxStage/ironrdp-agent"
        }
        $permissionCommand = "find `"$linuxStage`" -type d -exec chmod 0755 {} +; find `"$linuxStage`" -type f -exec chmod 0644 {} +; chmod 0755 `"$linuxStage/ai-crt`" `"$linuxStage/desktop/start-ai-crt.sh`"; [ -f `"$linuxStage/ironrdp-agent`" ] && chmod 0755 `"$linuxStage/ironrdp-agent`" || true"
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
            Where-Object { $_.Name -match "^ai-crt-v.*-linux-$($target.Arch)\.(deb|rpm)$" }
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
$helmArchive = Join-Path $dist "$prefix-kubernetes-universal-helm.tgz"
if ($helm -and (Test-Path -LiteralPath $helm)) {
    Write-Step "Package Helm chart"
    $helmOut = Join-Path $dist "_helm"
    New-Item -ItemType Directory -Force -Path $helmOut | Out-Null
    & $helm package (Join-Path $root "deploy\helm\ai-crt") --destination $helmOut
    if ($LASTEXITCODE -ne 0) {
        throw "Helm package failed"
    }
    Move-Item -LiteralPath (Get-ChildItem -LiteralPath $helmOut -Filter "*.tgz" | Select-Object -First 1 -ExpandProperty FullName) -Destination $helmArchive -Force
    Remove-Item -LiteralPath $helmOut -Recurse -Force
    $artifacts += $helmArchive
} elseif ($helmInWsl) {
    Write-Step "Package Helm chart with $ArmDistro"
    $linuxChart = Wsl-Path $ArmDistro (Join-Path $root "deploy\helm\ai-crt")
    $linuxOut = Wsl-Path $ArmDistro (Join-Path $dist "_helm")
    & wsl.exe -d $ArmDistro -- bash -lc "mkdir -p `"$linuxOut`" && helm package `"$linuxChart`" --destination `"$linuxOut`" && mv `"$linuxOut`"/*.tgz `"$(Wsl-Path $ArmDistro $helmArchive)`" && rmdir `"$linuxOut`""
    if ($LASTEXITCODE -ne 0) {
        throw "Helm package failed in $ArmDistro"
    }
    $artifacts += $helmArchive
} else {
    throw "Helm executable was not found on Windows or in $ArmDistro"
}

$k8sArchive = Join-Path $dist "$prefix-kubernetes-universal-manifests.tar.gz"
& "$env:SystemRoot\System32\tar.exe" -C (Join-Path $root "deploy") -czf $k8sArchive k8s
if ($LASTEXITCODE -ne 0) {
    throw "Failed to create $k8sArchive"
}
$artifacts += $k8sArchive

# Container compose / swarm bundles (web toggle env included in .env.example).
$composeStage = Join-Path $dist "_compose"
$swarmStage = Join-Path $dist "_swarm"
New-Item -ItemType Directory -Force -Path $composeStage, $swarmStage | Out-Null
Copy-Item -LiteralPath (Join-Path $root "deploy\docker\compose.yaml") -Destination $composeStage -Force
Copy-Item -LiteralPath (Join-Path $root "deploy\docker\stack.yaml") -Destination $swarmStage -Force
$envExample = "AI_CRT_IMAGE=ghcr.io/lucky95270/ai-crt:v$Version`nAI_CRT_PORT=8787`nAI_CRT_WEB_ENABLED=true`nAI_CRT_AUTH_TOKEN=replace-with-openssl-rand-base64-48`n"
[IO.File]::WriteAllText((Join-Path $composeStage ".env.example"), $envExample, $utf8NoBom)
[IO.File]::WriteAllText((Join-Path $swarmStage ".env.example"), $envExample, $utf8NoBom)
$composeArchive = Join-Path $dist "$prefix-compose-universal.tar.gz"
$swarmArchive = Join-Path $dist "$prefix-swarm-universal.tar.gz"
& "$env:SystemRoot\System32\tar.exe" -C $composeStage -czf $composeArchive .
if ($LASTEXITCODE -ne 0) { throw "Failed to create $composeArchive" }
& "$env:SystemRoot\System32\tar.exe" -C $swarmStage -czf $swarmArchive .
if ($LASTEXITCODE -ne 0) { throw "Failed to create $swarmArchive" }
Remove-Item -LiteralPath $composeStage, $swarmStage -Recurse -Force
$artifacts += $composeArchive
$artifacts += $swarmArchive

if (-not $SkipDocker) {
    Write-Step "Build and export Linux amd64 OCI image (runtime image with RDP engine)"
    $linuxRoot = Wsl-Path $X86Distro $root
    $linuxStageName = "$prefix-linux-x86_64"
    $linuxStage = Join-Path $dist $linuxStageName
    if (-not (Test-Path -LiteralPath (Join-Path $linuxStage "ai-crt"))) {
        throw "Linux x86_64 stage is required for the runtime image: $linuxStage"
    }
    # Assemble the same minimal build context the release workflow uses for
    # deploy/docker/Dockerfile.runtime: prebuilt binaries per TARGETARCH + web.
    $ctx = Join-Path $dist "_docker-context"
    New-Item -ItemType Directory -Force -Path (Join-Path $ctx "bin\amd64"), (Join-Path $ctx "web") | Out-Null
    Copy-Item -LiteralPath (Join-Path $linuxStage "ai-crt") -Destination (Join-Path $ctx "bin\amd64\ai-crt") -Force
    if (Test-Path -LiteralPath (Join-Path $linuxStage "ironrdp-agent")) {
        Copy-Item -LiteralPath (Join-Path $linuxStage "ironrdp-agent") -Destination (Join-Path $ctx "bin\amd64\ironrdp-agent") -Force
    }
    Copy-Item -Path (Join-Path $root "web\dist\*") -Destination (Join-Path $ctx "web") -Recurse -Force
    $linuxCtx = Wsl-Path $X86Distro $ctx
    $imageTag = "ai-crt:${Version}-linux-amd64"
    $dockerArchive = Join-Path $dist "$prefix-linux-amd64-docker.tar.gz"
    $linuxArchive = Wsl-Path $X86Distro $dockerArchive
    $dockerCommand = "set -o pipefail; cd `"$linuxRoot`" && docker build --platform linux/amd64 --build-arg TARGETARCH=amd64 -t `"$imageTag`" -f deploy/docker/Dockerfile.runtime `"$linuxCtx`" && docker save `"$imageTag`" | gzip -c > `"$linuxArchive`""
    & wsl.exe -d $X86Distro -- bash -lc $dockerCommand
    if ($LASTEXITCODE -ne 0) {
        throw "Docker image build or export failed in $X86Distro"
    }
    Remove-Item -LiteralPath $ctx -Recurse -Force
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
        Write-Step "Build embedded gateway binaries for Android ABIs"
        $ndkRoot = Join-Path $androidSdk "ndk"
        $ndkHome = if ($env:ANDROID_NDK_HOME -and (Test-Path -LiteralPath $env:ANDROID_NDK_HOME)) {
            $env:ANDROID_NDK_HOME
        } elseif (Test-Path -LiteralPath $ndkRoot) {
            Get-ChildItem -LiteralPath $ndkRoot -Directory | Sort-Object Name | Select-Object -Last 1 -ExpandProperty FullName
        } else {
            $null
        }
        if ($ndkHome) {
            $env:ANDROID_NDK_HOME = $ndkHome
            $cargoNdk = Join-Path $HOME ".cargo\bin\cargo-ndk.exe"
            if (-not (Test-Path -LiteralPath $cargoNdk)) {
                Push-Location $root
                try {
                    & cargo install cargo-ndk --locked
                    if ($LASTEXITCODE -ne 0) { throw "cargo-ndk install failed" }
                } finally {
                    Pop-Location
                }
            }
            & rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android | Out-Null
            $jniRoot = Join-Path $root "mobile\android\app\src\main\jniLibs"
            if (Test-Path -LiteralPath $jniRoot) { Remove-Item -LiteralPath $jniRoot -Recurse -Force }
            Push-Location $root
            $previousTargetDir = $env:CARGO_TARGET_DIR
            # Keep object files on an ASCII-only path: ld.lld on Windows cannot
            # open object paths containing non-ASCII (CJK) characters.
            $env:CARGO_TARGET_DIR = if (Test-Path -LiteralPath "F:\") { "F:\ai-crt-android-target" } else { Join-Path $env:TEMP "ai-crt-android-target" }
            try {
                # cargo-ndk exits non-zero after a successful build because the
                # crate produces a binary, not a cdylib; the binaries are
                # verified and copied explicitly below.
                & cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -t x86 build --locked --release -p ai-crt
                $androidAbiTriples = [ordered]@{
                    "arm64-v8a"   = "aarch64-linux-android"
                    "armeabi-v7a" = "armv7-linux-androideabi"
                    "x86_64"      = "x86_64-linux-android"
                    "x86"         = "i686-linux-android"
                }
                foreach ($abi in $androidAbiTriples.Keys) {
                    $triple = $androidAbiTriples[$abi]
                    $src = Join-Path $env:CARGO_TARGET_DIR "$triple\release\ai-crt"
                    if (-not (Test-Path -LiteralPath $src)) {
                        throw "Android embedded gateway build failed for $abi ($src missing)"
                    }
                    $dir = Join-Path $jniRoot $abi
                    New-Item -ItemType Directory -Force -Path $dir | Out-Null
                    Copy-Item -LiteralPath $src -Destination (Join-Path $dir "libaicrt.so") -Force
                }
            } finally {
                $env:CARGO_TARGET_DIR = $previousTargetDir
                Pop-Location
            }
        } else {
            Write-Warning "Android NDK was not found; APK will not contain the embedded gateway (libaicrt.so)"
        }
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
                "-PaiCrtVersionName=v$Version" `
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
        $androidArtifact = Join-Path $dist "$prefix-android-universal-debug.apk"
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
                Add-Type -AssemblyName System.IO.Compression.FileSystem
                $zip = [IO.Compression.ZipFile]::OpenRead($verifyApk)
                try {
                    $entryNames = @($zip.Entries | ForEach-Object { $_.FullName })
                    if ($entryNames -notcontains "assets/web/index.html") {
                        throw "Android APK is missing the bundled web UI (assets/web/index.html)"
                    }
                    foreach ($abi in @("arm64-v8a", "armeabi-v7a", "x86_64", "x86")) {
                        if ($entryNames -notcontains "lib/$abi/libaicrt.so") {
                            throw "Android APK is missing the embedded gateway for $abi (lib/$abi/libaicrt.so)"
                        }
                    }
                    $webCount = @($entryNames | Where-Object { $_ -like "assets/web/*" }).Count
                    Write-Host "APK contains $webCount web assets and 4 embedded gateway binaries"
                } finally {
                    $zip.Dispose()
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
    Write-Step "Verify RDP engine wiring"
    $env:AI_CRT_RDP_AGENT = Join-Path $root "target\rdp-agent\bin\ironrdp-agent.exe"
    if (-not (Test-Path -LiteralPath $env:AI_CRT_RDP_AGENT)) {
        $env:AI_CRT_RDP_AGENT = (Get-ChildItem -LiteralPath $dist -Recurse -Filter "ironrdp-agent.exe" | Select-Object -First 1 -ExpandProperty FullName)
    }
    & (Join-Path $root "target\release\ai-crt.exe") rdp doctor --json
    if ($LASTEXITCODE -ne 0) {
        throw "ai-crt rdp doctor failed"
    }
    $env:AI_CRT_RDP_AGENT = $null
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
