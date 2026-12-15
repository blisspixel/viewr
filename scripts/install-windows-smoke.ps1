[CmdletBinding()]
param(
    [string]$BinaryDirectory = "target/debug"
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$repositoryRoot = Split-Path -Parent $PSScriptRoot
$installer = Join-Path $repositoryRoot "install.ps1"
$binaryDirectory = if ([IO.Path]::IsPathRooted($BinaryDirectory)) {
    [IO.Path]::GetFullPath($BinaryDirectory)
}
else {
    [IO.Path]::GetFullPath((Join-Path $repositoryRoot $BinaryDirectory))
}
$mainBinary = Join-Path $binaryDirectory "viewr.exe"
$workerBinary = Join-Path $binaryDirectory "viewr-decode.exe"
foreach ($binary in @($mainBinary, $workerBinary)) {
    if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) {
        throw "missing installer smoke binary: $binary"
    }
}

function Get-ViewrVersionLine([string]$Binary) {
    $startInfo = [Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $Binary
    $startInfo.Arguments = "--version"
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true

    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $startInfo
    try {
        if (-not $process.Start()) {
            throw "viewr binary did not start for version validation"
        }
        $standardOutput = $process.StandardOutput.ReadToEndAsync()
        $standardError = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(10000)) {
            $process.Kill()
            throw "viewr binary did not finish version validation"
        }
        $output = $standardOutput.GetAwaiter().GetResult().Trim()
        $null = $standardError.GetAwaiter().GetResult()
        if ($process.ExitCode -ne 0) {
            throw "viewr binary did not report a usable version"
        }
        return $output
    }
    finally {
        $process.Dispose()
    }
}

$versionOutput = Get-ViewrVersionLine $mainBinary
$versionMatch = [regex]::Match([string]$versionOutput, '^viewr (.+)$')
if (-not $versionMatch.Success) {
    throw "viewr binary did not report a usable version"
}
$version = $versionMatch.Groups[1].Value
$tag = "v$version"
$target = "x86_64-pc-windows-msvc"
$prefix = "viewr-$version-$target"
$testRoot = Join-Path ([IO.Path]::GetTempPath()) (
    "installer-smoke-" + [Guid]::NewGuid().ToString("N")
)
$sourceRoot = Join-Path $testRoot $prefix
$sourceBin = Join-Path $sourceRoot "bin"
$localAppData = Join-Path $testRoot "local-app-data"
$installDir = Join-Path $localAppData "Programs\viewr"
$archiveName = "$prefix.zip"
$archivePath = Join-Path $testRoot $archiveName
$sidecarPath = "$archivePath.sha256"

function Copy-FixtureFile([string]$Source, [string]$RelativePath) {
    $destination = Join-Path $sourceRoot $RelativePath
    [IO.Directory]::CreateDirectory((Split-Path -Parent $destination)) | Out-Null
    Copy-Item -LiteralPath $Source -Destination $destination
}

function Get-FixtureRelativePath([string]$Root, [string]$Path) {
    $rootPrefix = [IO.Path]::GetFullPath($Root).TrimEnd("\") + "\"
    $fullPath = [IO.Path]::GetFullPath($Path)
    if (-not $fullPath.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) {
        throw "installer smoke file escaped its fixture root"
    }
    return $fullPath.Substring($rootPrefix.Length).Replace("\", "/")
}

function Invoke-RestMethod {
    param(
        [switch]$UseBasicParsing,
        [hashtable]$Headers,
        [string]$Uri
    )
    $null = $UseBasicParsing, $Headers, $Uri
    return $global:ViewrInstallerSmokeRelease
}

function Invoke-WebRequest {
    param(
        [switch]$UseBasicParsing,
        [hashtable]$Headers,
        [string]$Uri,
        [string]$OutFile
    )
    $null = $UseBasicParsing, $Headers, $Uri
    $fixture = if ($OutFile.EndsWith(".sha256", [StringComparison]::Ordinal)) {
        $global:ViewrInstallerSmokeSidecar
    }
    else {
        $global:ViewrInstallerSmokeArchive
    }
    Copy-Item -LiteralPath $fixture -Destination $OutFile
}

$previousLocalAppData = $env:LOCALAPPDATA
$previousStartMenu = $env:VIEWR_START_MENU_DIR
$previousUserPathFile = $env:VIEWR_USER_PATH_FILE
try {
    [IO.Directory]::CreateDirectory($sourceBin) | Out-Null
    Copy-FixtureFile $mainBinary "bin\viewr.exe"
    Copy-FixtureFile $workerBinary "bin\viewr-decode.exe"
    foreach ($document in @("LICENSE", "NOTICE", "README.md", "THIRD_PARTY_LICENSES.txt")) {
        Copy-FixtureFile (Join-Path $repositoryRoot $document) $document
    }

    $records = [Collections.Generic.List[object]]::new()
    foreach ($file in @(
        Get-ChildItem -LiteralPath $sourceRoot -File -Recurse | Sort-Object FullName
    )) {
        $relative = Get-FixtureRelativePath $sourceRoot $file.FullName
        $records.Add([ordered]@{
            mode = if ($relative.StartsWith("bin/", [StringComparison]::Ordinal)) { "0755" } else { "0644" }
            path = $relative
            sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash.ToLowerInvariant()
            size = [int64]$file.Length
        })
    }
    $manifest = [ordered]@{
        archive_format = "zip-store-v1"
        files = $records
        package_name = "viewr"
        rust_toolchain = "1.96.0"
        schema_version = 1
        source_date_epoch = 1700000000
        target = $target
        version = $version
    }
    [IO.File]::WriteAllText(
        (Join-Path $sourceRoot "release-manifest.json"),
        (($manifest | ConvertTo-Json -Depth 6) + "`n"),
        [Text.UTF8Encoding]::new($false)
    )

    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archiveStream = [IO.File]::Open($archivePath, [IO.FileMode]::CreateNew)
    $archive = [IO.Compression.ZipArchive]::new(
        $archiveStream,
        [IO.Compression.ZipArchiveMode]::Create
    )
    try {
        foreach ($file in @(
            Get-ChildItem -LiteralPath $sourceRoot -File -Recurse | Sort-Object FullName
        )) {
            $relative = Get-FixtureRelativePath $sourceRoot $file.FullName
            $entry = $archive.CreateEntry(
                "$prefix/$relative",
                [IO.Compression.CompressionLevel]::NoCompression
            )
            $input = [IO.File]::OpenRead($file.FullName)
            $output = $entry.Open()
            try {
                $input.CopyTo($output)
            }
            finally {
                $output.Dispose()
                $input.Dispose()
            }
        }
    }
    finally {
        $archive.Dispose()
        $archiveStream.Dispose()
    }

    $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $archivePath).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText(
        $sidecarPath,
        "$digest  $archiveName`n",
        [Text.UTF8Encoding]::new($false)
    )
    $downloadBase = "https://github.com/blisspixel/viewr/releases/download/$tag"
    $global:ViewrInstallerSmokeArchive = $archivePath
    $global:ViewrInstallerSmokeSidecar = $sidecarPath
    $global:ViewrInstallerSmokeRelease = [pscustomobject]@{
        tag_name = $tag
        draft = $false
        prerelease = $false
        assets = @(
            [pscustomobject]@{
                name = $archiveName
                browser_download_url = "$downloadBase/$archiveName"
            },
            [pscustomobject]@{
                name = "$archiveName.sha256"
                browser_download_url = "$downloadBase/$archiveName.sha256"
            }
        )
    }

    $menu = Join-Path $testRoot "start-menu"
    [IO.Directory]::CreateDirectory($menu) | Out-Null
    $env:VIEWR_START_MENU_DIR = $menu
    $shell = New-Object -ComObject WScript.Shell
    $otherShortcut = $shell.CreateShortcut((Join-Path $menu "other.lnk"))
    $otherShortcut.TargetPath = Join-Path $env:SystemRoot "notepad.exe"
    $otherShortcut.Save()
    $pathFile = Join-Path $testRoot "user-path.txt"
    $env:VIEWR_USER_PATH_FILE = $pathFile
    [IO.File]::WriteAllText(
        $pathFile,
        "C:\keep",
        [Text.UTF8Encoding]::new($false)
    )

    $env:LOCALAPPDATA = $localAppData
    $programsRootRejected = $false
    try {
        & $installer -Version $version -InstallDir (Join-Path $localAppData "Programs\") -NoPath -NoShortcut
    }
    catch {
        if ($_.Exception.Message -notlike "*subdirectory inside*") {
            throw
        }
        $programsRootRejected = $true
    }
    if (-not $programsRootRejected) {
        throw "installer accepted Programs root with trailing backslash as InstallDir"
    }

    & $installer -Version $version -InstallDir $installDir
    $firstMarker = Join-Path $installDir ".viewr-install.json"
    if (-not (Test-Path -LiteralPath $firstMarker -PathType Leaf)) {
        $installedNames = @(Get-ChildItem -LiteralPath $installDir -Force -Recurse |
            ForEach-Object { $_.Name }) -join ", "
        throw "first installation omitted its ownership marker; files: $installedNames"
    }
    $pathAfterFirst = [IO.File]::ReadAllText($pathFile)
    if ($pathAfterFirst -cne "C:\keep;$installDir") {
        throw "install did not append install dir to isolated PATH: $pathAfterFirst"
    }
    $installedShortcutPath = Join-Path $menu "viewr.lnk"
    if (-not (Test-Path -LiteralPath $installedShortcutPath -PathType Leaf)) {
        throw "install did not create the Start menu shortcut"
    }
    $installedShortcut = $shell.CreateShortcut($installedShortcutPath)
    if ([IO.Path]::GetFullPath($installedShortcut.TargetPath) -ine [IO.Path]::GetFullPath((Join-Path $installDir "viewr.exe"))) {
        throw "Start menu shortcut targeted unexpected executable: $($installedShortcut.TargetPath)"
    }
    & $installer -Version $version -InstallDir $installDir
    $pathAfterReinstall = [IO.File]::ReadAllText($pathFile)
    if ($pathAfterReinstall -cne "C:\keep;$installDir") {
        throw "reinstall duplicated or modified isolated PATH: $pathAfterReinstall"
    }

    $installedVersion = Get-ViewrVersionLine (Join-Path $installDir "viewr.exe")
    if ($installedVersion -cne "viewr $version") {
        throw "installed fixture did not report the selected version"
    }
    $marker = Get-Content -LiteralPath (Join-Path $installDir ".viewr-install.json") -Raw |
        ConvertFrom-Json
    if ($marker.repository -cne "blisspixel/viewr" -or
        $marker.version -cne $version -or
        $marker.target -cne $target) {
        throw "installed ownership marker does not match the release"
    }
    $leftovers = @(Get-ChildItem -LiteralPath (Split-Path -Parent $installDir) -Force |
        Where-Object { $_.Name -like "viewr.installing.*" -or $_.Name -like "viewr.backup.*" })
    if ($leftovers.Count -ne 0) {
        throw "installer left staging or backup directories behind"
    }

    $beforeFailure = @{}
    foreach ($file in @(Get-ChildItem -LiteralPath $installDir -File -Force)) {
        $beforeFailure[$file.Name] = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash
    }

    $global:ViewrInstallerSmokeFailActivation = $true
    $global:ViewrInstallerSmokeInstallDir = $installDir
    function Move-Item {
        param([string]$LiteralPath, [string]$Destination)
        if ($global:ViewrInstallerSmokeFailActivation -and
            $LiteralPath -like "*viewr.installing.*" -and
            $Destination -ceq $global:ViewrInstallerSmokeInstallDir) {
            $global:ViewrInstallerSmokeFailActivation = $false
            throw "simulated activation failure"
        }
        Microsoft.PowerShell.Management\Move-Item -LiteralPath $LiteralPath -Destination $Destination
    }

    $activationFailed = $false
    try {
        & $installer -Version $version -InstallDir $installDir -NoPath -NoShortcut
    }
    catch {
        if ($_.Exception.Message -cne "simulated activation failure") {
            throw
        }
        $activationFailed = $true
    }
    if (-not $activationFailed) {
        throw "installer did not exercise the simulated activation failure"
    }
    foreach ($file in @(Get-ChildItem -LiteralPath $installDir -File -Force)) {
        if (-not $beforeFailure.ContainsKey($file.Name) -or
            (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash -cne $beforeFailure[$file.Name]) {
            throw "failed activation changed the previous installation"
        }
        $null = $beforeFailure.Remove($file.Name)
    }
    if ($beforeFailure.Count -ne 0) {
        throw "failed activation removed a previous installation file"
    }
    $leftovers = @(Get-ChildItem -LiteralPath (Split-Path -Parent $installDir) -Force |
        Where-Object { $_.Name -like "viewr.installing.*" -or $_.Name -like "viewr.backup.*" })
    if ($leftovers.Count -ne 0) {
        throw "failed activation left staging or backup directories behind"
    }

    $notes = Join-Path $installDir "user-notes.txt"
    [IO.File]::WriteAllText($notes, "keep these notes", [Text.UTF8Encoding]::new($false))
    $refused = $false
    try {
        & $installer -Uninstall -InstallDir $installDir -NoPath -NoShortcut
    }
    catch {
        if ($_.Exception.Message -notlike "*unexpected path*") {
            throw
        }
        $refused = $true
    }
    if (-not $refused) {
        throw "uninstall removed an installation that contained an unexpected file"
    }
    if ((Get-Content -LiteralPath $notes -Raw) -cne "keep these notes") {
        throw "uninstall changed an unexpected file"
    }
    Remove-Item -LiteralPath $notes -Force

    # Verify trailing-backslash PATH entries are also cleaned up on uninstall.
    [IO.File]::WriteAllText(
        $pathFile,
        "C:\keep;$installDir\`n",
        [Text.UTF8Encoding]::new($false)
    )
    & $installer -Uninstall -InstallDir $installDir
    if (Test-Path -LiteralPath $installDir) {
        throw "uninstall left the installer-owned directory"
    }
    $updatedPath = [IO.File]::ReadAllText($pathFile)
    if ($updatedPath -cne "C:\keep") {
        throw "uninstall changed an unrelated PATH entry: $updatedPath"
    }
    if (Test-Path -LiteralPath (Join-Path $menu "viewr.lnk")) {
        throw "uninstall left the Start menu shortcut"
    }
    if (-not (Test-Path -LiteralPath (Join-Path $menu "other.lnk") -PathType Leaf)) {
        throw "uninstall removed an unrelated shortcut"
    }
    & $installer -Uninstall -InstallDir $installDir -NoPath -NoShortcut
    Write-Host "install-windows-smoke: PASS"
}
finally {
    $env:LOCALAPPDATA = $previousLocalAppData
    $env:VIEWR_START_MENU_DIR = $previousStartMenu
    $env:VIEWR_USER_PATH_FILE = $previousUserPathFile
    $global:ViewrInstallerSmokeArchive = $null
    $global:ViewrInstallerSmokeSidecar = $null
    $global:ViewrInstallerSmokeRelease = $null
    $global:ViewrInstallerSmokeFailActivation = $null
    $global:ViewrInstallerSmokeInstallDir = $null
    if (Test-Path -LiteralPath $testRoot) {
        for ($attempt = 1; $attempt -le 5; $attempt++) {
            try {
                [IO.Directory]::Delete($testRoot, $true)
                break
            }
            catch [IO.IOException], [UnauthorizedAccessException] {
                if ($attempt -eq 5) {
                    throw
                }
                Start-Sleep -Milliseconds (50 * $attempt)
            }
        }
    }
}
