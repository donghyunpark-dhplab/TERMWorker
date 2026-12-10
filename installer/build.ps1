# Builds the TermWorker Windows release: the NSIS installer that upgrades 0.3.x in place.
#
#   Usage:   powershell -NoProfile -ExecutionPolicy Bypass -File installer\build.ps1 [-AllowDirty] [-SkipBuild]
#   Output:  dist\TermWorker-<version>-windows-x64-setup.exe   (release file name rule, DECISIONS 2026-12-01)
#            dist\SHA256SUMS.windows
#
#   -AllowDirty  build from a working tree with uncommitted changes. For testing the script only.
#   -SkipBuild   use the existing target\release\termworker.exe (still checked) and only make the installer.
#
# Requires: Rust (MSVC toolchain) with cargo, Node.js, git, NSIS 3 (makensis). cargo, node, git: PATH only.
# makensis: PATH, then %ProgramFiles(x86)%\NSIS, %ProgramFiles%\NSIS, then the NSIS that Tauri's bundler
# cached in %LOCALAPPDATA%\tauri\NSIS (a plain NSIS 3 with the plugins that ship with NSIS). Nothing is installed.
# Steps: checks (RUSTFLAGS unset, clean git tree, third-party notices up to date)
#        -> path hiding (--remap-path-prefix, /d1trimfile:) and +crt-static -> cargo build --release --locked
#        -> C runtime import check (installer\check-imports.ps1) -> user path check of the exe
#        -> makensis installer\termworker.nsi -> SHA256SUMS.windows.
# The environment variables the script sets are restored when it ends.
[CmdletBinding()]
param([switch]$AllowDirty, [switch]$SkipBuild)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$rustflagsVar = 'CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS'

function Find-Tool {
    param([string]$Name, [string]$Hint)
    $cmd = Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $cmd) { throw "$Name was not found on PATH. $Hint" }
    return $cmd.Source
}

function Find-Makensis {
    $cmd = Get-Command 'makensis.exe' -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd) { return $cmd.Source }
    $candidates = @(
        (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'),
        (Join-Path $env:ProgramFiles 'NSIS\makensis.exe'),
        (Join-Path $env:LOCALAPPDATA 'tauri\NSIS\makensis.exe')
    )
    foreach ($c in $candidates) { if ($c -and (Test-Path $c)) { return $c } }
    throw 'makensis.exe (NSIS 3) was not found on PATH, in %ProgramFiles(x86)%\NSIS, %ProgramFiles%\NSIS or %LOCALAPPDATA%\tauri\NSIS. Install NSIS (https://nsis.sourceforge.io) and run again.'
}

function Invoke-Native {
    # Runs a program with ErrorActionPreference Continue (see RouteWorker's build.ps1): check $LASTEXITCODE after it.
    param([string]$Exe, [string[]]$Arguments)
    $eap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { & $Exe @Arguments } finally { $ErrorActionPreference = $eap }
}

function Get-PackageVersion {
    # `version = "x.y.z"` of the [package] table in Cargo.toml.
    param([string]$Path)
    $section = $null
    foreach ($line in Get-Content -Path $Path) {
        if ($line -match '^\s*\[([^\]]+)\]\s*(#.*)?$') { $section = $Matches[1].Trim(); continue }
        if ($section -eq 'package' -and $line -match '^\s*version\s*=\s*"([^"]+)"') { return $Matches[1] }
    }
    throw "No version in [package] of $Path"
}

function Get-FullPath {
    param([string]$Path)
    return [IO.Path]::GetFullPath($Path).TrimEnd('\')
}

function Get-ShortPath {
    # 8.3 short name of an existing folder, or $null.
    param([string]$Path)
    try {
        $fso = New-Object -ComObject Scripting.FileSystemObject
        return $fso.GetFolder($Path).ShortPath.TrimEnd('\')
    } catch {
        return $null
    }
}

function Find-UserPath {
    # Counts of each needle in the file's bytes, ASCII and UTF-16LE, case-insensitive. Returns hits only.
    param([string]$File, [string[]]$Needles)
    $latin1 = [Text.Encoding]::GetEncoding(28591)
    $text = $latin1.GetString([IO.File]::ReadAllBytes($File))
    $hits = @()
    foreach ($needle in $Needles) {
        $forms = @(
            @{ Encoding = 'ASCII'; Pattern = $needle },
            @{ Encoding = 'UTF-16LE'; Pattern = $latin1.GetString([Text.Encoding]::Unicode.GetBytes($needle)) }
        )
        foreach ($f in $forms) {
            $n = [regex]::Matches($text, [regex]::Escape($f.Pattern), 'IgnoreCase').Count
            if ($n -gt 0) { $hits += ('{0} ({1}): {2}' -f $needle, $f.Encoding, $n) }
        }
    }
    return $hits
}

$saved = @{}
foreach ($var in @($rustflagsVar, 'CL')) { $saved[$var] = [Environment]::GetEnvironmentVariable($var, 'Process') }
Push-Location $root
try {
    $version = Get-PackageVersion (Join-Path $root 'crates\tw-app\Cargo.toml')
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "The version '$version' is not x.y.z" }
    Write-Host "== TermWorker $version"
    if ($AllowDirty) {
        Write-Warning 'TEST BUILD (-AllowDirty): the working tree may hold uncommitted changes. Do not publish this installer.'
    }

    # --- Tools ---
    $cargo = Find-Tool 'cargo' 'Install Rust (https://rustup.rs) or add its bin folder to PATH.'
    $node = Find-Tool 'node' 'Install Node.js or add it to PATH.'
    $git = Find-Tool 'git' 'Install Git or add it to PATH.'
    $makensis = Find-Makensis
    Write-Host "== makensis: $makensis"

    # --- 1. Checks ---
    foreach ($var in @('RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', $rustflagsVar)) {
        $value = [Environment]::GetEnvironmentVariable($var)
        if (-not [string]::IsNullOrEmpty($value)) {
            throw "$var is set ('$value'). It would replace the rustflags this script sets. Clear it and run again."
        }
    }

    Write-Host '== git status'
    $status = Invoke-Native $git @('status', '--porcelain')
    if ($LASTEXITCODE -ne 0) { throw "git status failed (exit code $LASTEXITCODE)" }
    if ($status) {
        if (-not $AllowDirty) {
            $status | ForEach-Object { Write-Host "  $_" }
            throw 'The working tree has uncommitted changes. Commit them first (a release is built from a commit).'
        }
        Write-Warning ('TEST BUILD: {0} uncommitted change(s) in the working tree.' -f @($status).Count)
    }

    # A BOM in Cargo.toml breaks cargo-deb ("no version"); Cargo.toml and *.rs must be BOM-free.
    Write-Host '== BOM check (Cargo.toml, *.rs)'
    $bomFiles = @()
    foreach ($f in (Invoke-Native $git @('ls-files', '--', 'Cargo.toml', '*/Cargo.toml', '*.rs'))) {
        $full = Join-Path $root $f
        if (-not (Test-Path $full)) { continue }
        $head = New-Object byte[] 3
        $fs = [IO.File]::OpenRead($full)
        try { [void]$fs.Read($head, 0, 3) } finally { $fs.Dispose() }
        if ($head[0] -eq 0xEF -and $head[1] -eq 0xBB -and $head[2] -eq 0xBF) { $bomFiles += $f }
    }
    if ($bomFiles) { throw ('These files start with a UTF-8 BOM (EF BB BF): ' + ($bomFiles -join ', ')) }

    Write-Host '== node scripts/gen-third-party-notices.mjs --check'
    Invoke-Native $node @('scripts/gen-third-party-notices.mjs', '--check')
    if ($LASTEXITCODE -ne 0) {
        throw "Third-party notices check failed (exit code $LASTEXITCODE). If it says STALE, run node scripts/gen-third-party-notices.mjs and commit THIRD-PARTY-NOTICES.txt."
    }

    # --- 2. Path hiding: no path of this PC (account name) in the exe ---
    # Folders: cargo home (registry sources), rustup home (std sources), the repository and the target
    # folder (build script output, OUT_DIR; it can be outside the repository via CARGO_TARGET_DIR).
    # rustc applies the last matching --remap-path-prefix, so the target folder comes after the repository.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
    $metaJson = (Invoke-Native $cargo @('metadata', '--format-version', '1', '--no-deps', '--locked')) -join "`n"
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed (exit code $LASTEXITCODE)" }
    $targetDir = ($metaJson | ConvertFrom-Json).target_directory
    $remap = [ordered]@{
        (Get-FullPath $cargoHome) = '/cargo'
        (Get-FullPath $rustupHome) = '/rustup'
        (Get-FullPath $root) = '/build'
        (Get-FullPath $targetDir) = '/target'
    }
    foreach ($p in $remap.Keys) {
        # The variable is split at spaces, so a folder with a space cannot be remapped this way.
        if ($p -match '\s') { throw "Folder path has a space and cannot be hidden with $rustflagsVar : $p" }
    }
    # +crt-static: the C runtime goes into the exe, so it runs without the Visual C++ Redistributable.
    # .cargo\config.toml sets it too; it is repeated here so that this variable cannot drop it.
    $rustflags = (@('-C target-feature=+crt-static') +
        ($remap.Keys | ForEach-Object { "--remap-path-prefix=$_=$($remap[$_])" })) -join ' '
    [Environment]::SetEnvironmentVariable($rustflagsVar, $rustflags, 'Process')

    # C code compiled by MSVC (QuickJS in rquickjs-sys: its assert() puts the full path of the .c file into
    # the exe as a wide string): trim the same folders and the profile folder from __FILE__, long and 8.3
    # short names. The compiler's own CL variable is used: the cc crate ignores /d1trimfile in CFLAGS here
    # (found with the first release build, which had the account name in five wide strings).
    New-Item -ItemType Directory -Force $targetDir | Out-Null
    $trim = @()
    # MSVC trims only the first prefix that matches, so the longest (most specific) folders come first.
    foreach ($p in @(@($remap.Keys) + @($env:USERPROFILE) | Sort-Object { (Get-FullPath $_).Length } -Descending)) {
        $long = Get-FullPath $p
        if ($long -notmatch '\s') { $trim += "/d1trimfile:$long\" }
        $short = Get-ShortPath $long
        if ($short -and $short -ne $long) { $trim += "/d1trimfile:$short\" }
    }
    $cl = (@($saved['CL']) + ($trim | Select-Object -Unique) | Where-Object { $_ }) -join ' '
    [Environment]::SetEnvironmentVariable('CL', $cl, 'Process')
    Write-Host '== path hiding'
    $remap.Values | ForEach-Object { Write-Host "  --remap-path-prefix=<...>=$_" }
    Write-Host ('  CL: {0} /d1trimfile: prefixes' -f @($trim | Select-Object -Unique).Count)

    # --- 3. Release build ---
    $exe = Join-Path $targetDir 'release\termworker.exe'
    if ($SkipBuild) {
        Write-Host '== cargo build skipped (-SkipBuild)'
    } else {
        Write-Host '== cargo build --release --locked -p tw-app'
        Invoke-Native $cargo @('build', '--release', '--locked', '-p', 'tw-app')
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit code $LASTEXITCODE)" }
    }
    if (-not (Test-Path $exe)) { throw "Build output not found: $exe" }

    # The exe must not import the C runtime DLLs (VCRUNTIME140.dll, MSVCP140.dll, api-ms-win-crt-*).
    Write-Host '== installer\check-imports.ps1'
    $ps = Join-Path $PSHOME 'powershell.exe'
    Invoke-Native $ps @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File',
        (Join-Path $PSScriptRoot 'check-imports.ps1'), '-Path', $exe)
    if ($LASTEXITCODE -ne 0) { throw "check-imports.ps1 failed (exit code $LASTEXITCODE): the exe needs the C runtime DLLs." }

    # --- 4. User path check of the exe: no profile path, account name or AppData folder ---
    Write-Host '== user path check'
    $needles = @('C:\Users\', 'C:/Users/', '\AppData\', '/AppData/')
    if ($env:USERNAME) { $needles += $env:USERNAME }
    # The folder the repository sits in (a build path that escaped trimming shows it). Not the repository's own
    # name: case-insensitively it can equal the product name.
    $needles += @(Split-Path (Split-Path $root -Parent) -Leaf) | Where-Object { $_ -and $_.Length -ge 4 }
    $hits = @(Find-UserPath -File $exe -Needles $needles)
    if ($hits.Count -gt 0) {
        $hits | ForEach-Object { Write-Host "  $_" }
        throw "The exe contains a path of this PC ($($hits.Count) kind(s) of hit above). No installer was made."
    }
    Write-Host ('  0 hits ({0} needles, ASCII and UTF-16LE)' -f $needles.Count)

    # --- 5. Files of the installer ---
    foreach ($rel in @('THIRD-PARTY-NOTICES.txt', 'LICENSE-MIT', 'LICENSE-APACHE', 'crates\tw-app\assets\app-icon\icon.ico')) {
        if (-not (Test-Path (Join-Path $root $rel))) { throw "Missing file for the installer: $rel" }
    }

    # --- 6. Installer ---
    Write-Host '== makensis'
    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force $dist | Out-Null
    $setupName = "TermWorker-$version-windows-x64-setup.exe"
    $setup = Join-Path $dist $setupName
    $sums = Join-Path $dist 'SHA256SUMS.windows'
    foreach ($old in @($setup, $sums)) { if (Test-Path $old) { Remove-Item $old -Force } }
    Invoke-Native $makensis @('/V2', "/DVERSION=$version", "/DVERSIONWITHBUILD=$version.0", "/DOUTFILE=$setup",
        "/DMAINBINARYSRCPATH=$exe", "/DSRCDIR=$root", (Join-Path $PSScriptRoot 'termworker.nsi'))
    if ($LASTEXITCODE -ne 0) { throw "makensis failed (exit code $LASTEXITCODE)" }
    if (-not (Test-Path $setup)) { throw "The installer was not created: $setup" }

    # --- 7. SHA256SUMS.windows (sha256sum format, LF) ---
    $hash = (Get-FileHash -Path $setup -Algorithm SHA256).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText($sums, "$hash  $setupName`n", (New-Object Text.UTF8Encoding($false)))

    # --- Summary ---
    $item = Get-Item $setup
    Write-Host ''
    Write-Host '== Done'
    Write-Host $item.FullName
    Write-Host ('  size:   {0:N0} bytes ({1:N1} MB)' -f $item.Length, ($item.Length / 1MB))
    Write-Host ('  sha256: {0}' -f $hash)
    Write-Host ('  exe:    {0} ({1:N0} bytes)' -f $exe, (Get-Item $exe).Length)
    Write-Host $sums
    if ($AllowDirty) {
        Write-Warning 'TEST BUILD (-AllowDirty): built from a working tree that may hold uncommitted changes. Do not publish this installer.'
    }
} finally {
    foreach ($var in $saved.Keys) { [Environment]::SetEnvironmentVariable($var, $saved[$var], 'Process') }
    Pop-Location
}
