#Requires -Version 5.1

[CmdletBinding()]
param(
    [string]$Version = "latest",
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\viewr",
    [switch]$NoPath,
    [switch]$NoShortcut,
    [switch]$Uninstall,
    [string]$LocalRelease = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$repository = "blisspixel/viewr"
$apiBase = "https://api.github.com/repos/$repository"
$releaseBase = "https://github.com/$repository/releases"
$target = "x86_64-pc-windows-msvc"

function Stop-Install([string]$Message) {
    throw "viewr installer: $Message"
}

function Get-Sha256([string]$Path) {
    (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}

function Format-ReleaseLookupFailure($ErrorRecord) {
    $statusCode = $null
    $exception = $ErrorRecord.Exception
    while ($null -ne $exception) {
        if ($exception -is [Net.WebException] -and $exception.Response -is [Net.HttpWebResponse]) {
            $statusCode = [int]([Net.HttpWebResponse]$exception.Response).StatusCode
            break
        }
        $exception = $exception.InnerException
    }
    $message = [string]$ErrorRecord.Exception.Message
    if ([string]::IsNullOrWhiteSpace($message)) {
        $message = "unknown error"
    }
    # Never echo credentials if a transport library embeds them in the message.
    $message = [regex]::Replace(
        $message,
        '(?i)\b(Bearer|token|Authorization)\s+\S+',
        '$1 [redacted]'
    )
    if ($null -ne $statusCode) {
        return "HTTP ${statusCode}: $message"
    }
    return $message
}

function Invoke-HttpsRequest {
    param(
        [Parameter(Mandatory = $true)][string]$Uri,
        [hashtable]$Headers = @{},
        [string]$OutFile = "",
        [int]$MaxRedirection = 5,
        [int]$TimeoutMs = 60000,
        [int64]$MaxBytes = 268435456
    )

    $currentUri = [Uri]::new($Uri)
    if ($currentUri.Scheme -cne "https") {
        Stop-Install "refusing non-HTTPS URL"
    }
    $activeHeaders = $Headers

    for ($hop = 0; $hop -le $MaxRedirection; $hop++) {
        $request = [Net.HttpWebRequest][Net.WebRequest]::Create($currentUri)
        $request.Method = "GET"
        $request.AllowAutoRedirect = $false
        $request.Timeout = $TimeoutMs
        $request.ReadWriteTimeout = $TimeoutMs
        $request.AutomaticDecompression = [Net.DecompressionMethods]::GZip -bor [Net.DecompressionMethods]::Deflate
        $request.UserAgent = "viewr-installer"
        foreach ($entry in $activeHeaders.GetEnumerator()) {
            $key = [string]$entry.Key
            $value = [string]$entry.Value
            if ($key -ieq "Accept") {
                $request.Accept = $value
            }
            elseif ($key -ieq "User-Agent") {
                $request.UserAgent = $value
            }
            else {
                $request.Headers[$key] = $value
            }
        }

        $response = $null
        try {
            try {
                $response = [Net.HttpWebResponse]$request.GetResponse()
            }
            catch [Net.WebException] {
                if ($_.Exception.Response -is [Net.HttpWebResponse]) {
                    $candidate = [Net.HttpWebResponse]$_.Exception.Response
                    $candidateCode = [int]$candidate.StatusCode
                    if ($candidateCode -in @(301, 302, 303, 307, 308)) {
                        $response = $candidate
                    }
                    else {
                        $candidate.Dispose()
                        throw
                    }
                }
                else {
                    throw
                }
            }

            $statusCode = [int]$response.StatusCode
            if ($statusCode -in @(301, 302, 303, 307, 308)) {
                if ($hop -eq $MaxRedirection) {
                    Stop-Install "HTTPS request exceeded maximum redirection count"
                }
                $location = $response.Headers["Location"]
                if ([string]::IsNullOrWhiteSpace($location)) {
                    Stop-Install "HTTPS redirect is missing a Location header"
                }
                $nextUri = [Uri]::new($currentUri, $location)
                if ($nextUri.Scheme -cne "https") {
                    Stop-Install "refusing redirect to a non-HTTPS URL"
                }
                if ($nextUri.Host -ine $currentUri.Host) {
                    $activeHeaders = @{}
                }
                $currentUri = $nextUri
                continue
            }
            if ($statusCode -lt 200 -or $statusCode -ge 300) {
                Stop-Install "HTTPS request returned unexpected HTTP status $statusCode"
            }

            $responseStream = $response.GetResponseStream()
            try {
                if (-not [string]::IsNullOrEmpty($OutFile)) {
                    $outputStream = [IO.File]::Create($OutFile)
                    try {
                        $buffer = New-Object byte[] 65536
                        $totalRead = [int64]0
                        while (($read = $responseStream.Read($buffer, 0, $buffer.Length)) -gt 0) {
                            $totalRead += [int64]$read
                            if ($totalRead -gt $MaxBytes) {
                                Stop-Install "HTTPS download exceeds maximum allowed size"
                            }
                            $outputStream.Write($buffer, 0, $read)
                        }
                    }
                    finally {
                        $outputStream.Dispose()
                    }
                    return $null
                }
                $memory = [IO.MemoryStream]::new()
                try {
                    $buffer = New-Object byte[] 16384
                    $totalRead = [int64]0
                    while (($read = $responseStream.Read($buffer, 0, $buffer.Length)) -gt 0) {
                        $totalRead += [int64]$read
                        if ($totalRead -gt $MaxBytes) {
                            Stop-Install "HTTPS response exceeds maximum allowed size"
                        }
                        $memory.Write($buffer, 0, $read)
                    }
                    return [Text.Encoding]::UTF8.GetString($memory.ToArray())
                }
                finally {
                    $memory.Dispose()
                }
            }
            finally {
                $responseStream.Dispose()
            }
        }
        finally {
            if ($null -ne $response) {
                $response.Dispose()
            }
        }
    }
    Stop-Install "HTTPS request exceeded maximum redirection count"
}

function Remove-DirectoryWithRetry([string]$Directory, [int]$MaxAttempts = 10) {
    for ($attempt = 1; $attempt -le $MaxAttempts; $attempt++) {
        if (-not (Test-Path -LiteralPath $Directory)) {
            return
        }
        try {
            [IO.Directory]::Delete($Directory, $true)
            return
        }
        catch {
            $inner = if ($null -ne $_.Exception.InnerException) {
                $_.Exception.InnerException
            }
            else {
                $_.Exception
            }
            if ($inner -is [IO.DirectoryNotFoundException]) {
                return
            }
            $transient = ($inner -is [IO.IOException]) -or ($inner -is [UnauthorizedAccessException])
            if (-not $transient -or $attempt -eq $MaxAttempts) {
                throw
            }
            Start-Sleep -Milliseconds (50 * $attempt)
        }
    }
}

function Invoke-ViewrProbe(
    [string]$Binary,
    [ValidateSet("--version", "doctor")][string]$Argument,
    [string]$FailureMessage
) {
    $startInfo = [Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $Binary
    $startInfo.Arguments = $Argument
    $startInfo.WorkingDirectory = Split-Path -Parent $Binary
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    $startInfo.EnvironmentVariables.Remove("VIEWR_DECODE_BIN")

    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $startInfo
    try {
        if (-not $process.Start()) {
            Stop-Install $FailureMessage
        }
        $standardOutput = $process.StandardOutput.ReadToEndAsync()
        $standardError = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(15000)) {
            try {
                $process.Kill()
            }
            catch {
                # The process may have exited between the timeout and termination.
            }
            $process.WaitForExit()
            $null = $standardOutput.GetAwaiter().GetResult()
            $null = $standardError.GetAwaiter().GetResult()
            Stop-Install "$FailureMessage within 15 seconds"
        }
        $output = $standardOutput.GetAwaiter().GetResult().Trim()
        $null = $standardError.GetAwaiter().GetResult()
        if ($process.ExitCode -ne 0) {
            Stop-Install $FailureMessage
        }
        return $output
    }
    finally {
        $process.Dispose()
    }
}

if (-not [Environment]::Is64BitOperatingSystem) {
    Stop-Install "a 64-bit Windows installation is required"
}
if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
    Stop-Install "LOCALAPPDATA is not available"
}

$InstallDir = [IO.Path]::GetFullPath($InstallDir).TrimEnd('\', '/')
$localPrograms = [IO.Path]::GetFullPath("$env:LOCALAPPDATA\Programs").TrimEnd('\', '/')
if (-not $InstallDir.StartsWith($localPrograms + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    Stop-Install "InstallDir must be a subdirectory inside the current user's LocalAppData Programs directory"
}

function Test-OwnedViewrDirectory([string]$Directory) {
    $item = Get-Item -LiteralPath $Directory -Force
    if (-not $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Stop-Install "refusing to remove an installation that is not a regular directory"
    }
    $allowedNames = @(
        ".viewr-install.json",
        "viewr.exe",
        "viewr-decode.exe",
        "LICENSE",
        "NOTICE",
        "README.md",
        "THIRD_PARTY_LICENSES.txt",
        "release-manifest.json"
    )
    $marker = Join-Path $Directory ".viewr-install.json"
    if (-not (Test-Path -LiteralPath $marker -PathType Leaf)) {
        $names = @(Get-ChildItem -LiteralPath $Directory -Force | ForEach-Object { $_.Name })
        $unexpected = @($names | Where-Object { $_ -notin @("viewr.exe", "viewr-decode.exe") })
        if ($unexpected.Count -ne 0 -or
            -not (Test-Path -LiteralPath (Join-Path $Directory "viewr.exe") -PathType Leaf) -or
            -not (Test-Path -LiteralPath (Join-Path $Directory "viewr-decode.exe") -PathType Leaf)) {
            Stop-Install "refusing to remove an installation not owned by the viewr installer"
        }
        foreach ($legacyName in @("viewr.exe", "viewr-decode.exe")) {
            if ((Get-Item -LiteralPath (Join-Path $Directory $legacyName) -Force).Attributes -band
                [IO.FileAttributes]::ReparsePoint) {
                Stop-Install "legacy installation contains a linked executable"
            }
        }
        $allowedNames = @("viewr.exe", "viewr-decode.exe")
    }
    else {
        $markerItem = Get-Item -LiteralPath $marker -Force
        if ($markerItem.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            Stop-Install "existing installer ownership marker is not a regular file"
        }
        try {
            $ownership = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json
        }
        catch {
            Stop-Install "existing installer ownership marker is invalid"
        }
        $repositoryProperty = $ownership.PSObject.Properties["repository"]
        if ($null -eq $repositoryProperty -or [string]$repositoryProperty.Value -cne $repository) {
            Stop-Install "refusing to remove an installation with a foreign ownership marker"
        }
    }
    foreach ($child in @(Get-ChildItem -LiteralPath $Directory -Force)) {
        if ($child.PSIsContainer -or
            ($child.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
            $child.Name -notin $allowedNames) {
            Stop-Install "refusing to remove an installation with an unexpected path: $($child.Name)"
        }
    }
}

function Remove-ViewrInstallDirFromPath([string]$PathValue, [string]$Directory) {
    $target = $Directory.Trim().TrimEnd('\', '/')
    $found = $false
    $segments = [Collections.Generic.List[string]]::new()
    foreach ($raw in ($PathValue -split ';')) {
        $trimmed = $raw.Trim()
        if (-not [string]::IsNullOrWhiteSpace($trimmed) -and $trimmed.TrimEnd('\', '/') -ieq $target) {
            $found = $true
            continue
        }
        if (-not [string]::IsNullOrWhiteSpace($trimmed)) {
            $segments.Add($trimmed)
        }
    }
    if (-not $found) {
        return $PathValue
    }
    return ($segments -join ';')
}

function Resolve-IsolatedOverridePath([string]$RawPath, [string]$Name, [switch]$Directory) {
    if (-not [IO.Path]::IsPathRooted($RawPath)) {
        Stop-Install "$Name must be an absolute path"
    }
    $resolved = [IO.Path]::GetFullPath($RawPath)
    if (Test-Path -LiteralPath $resolved) {
        $item = Get-Item -LiteralPath $resolved -Force
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            Stop-Install "$Name must not be a link or reparse point"
        }
        if ($Directory -and -not $item.PSIsContainer) {
            Stop-Install "$Name must be a directory"
        }
        if (-not $Directory -and $item.PSIsContainer) {
            Stop-Install "$Name must be a file"
        }
    }
    return $resolved
}

if ($Uninstall) {
    $removed = $false
    if (Test-Path -LiteralPath $InstallDir) {
        Test-OwnedViewrDirectory $InstallDir
        Remove-DirectoryWithRetry $InstallDir
        $removed = $true
    }
    if (-not $NoPath) {
        $pathFile = $env:VIEWR_USER_PATH_FILE
        if (-not [string]::IsNullOrWhiteSpace($pathFile)) {
            $pathFile = Resolve-IsolatedOverridePath $pathFile "VIEWR_USER_PATH_FILE"
            $userPath = ""
            if (Test-Path -LiteralPath $pathFile -PathType Leaf) {
                $userPath = [IO.File]::ReadAllText($pathFile)
            }
            $updatedPath = Remove-ViewrInstallDirFromPath $userPath $InstallDir
            if ($updatedPath -cne $userPath) {
                $removed = $true
            }
            [IO.File]::WriteAllText(
                $pathFile,
                $updatedPath,
                [Text.UTF8Encoding]::new($false)
            )
        }
        else {
            $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
            if (-not [string]::IsNullOrEmpty($userPath)) {
                $updatedPath = Remove-ViewrInstallDirFromPath $userPath $InstallDir
                if ($updatedPath -cne $userPath) {
                    [Environment]::SetEnvironmentVariable("Path", $updatedPath, "User")
                    $env:Path = Remove-ViewrInstallDirFromPath $env:Path $InstallDir
                    $removed = $true
                }
            }
        }
    }
    if (-not $NoShortcut) {
        $programs = $env:VIEWR_START_MENU_DIR
        if ([string]::IsNullOrWhiteSpace($programs)) {
            $programs = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
        }
        else {
            $programs = Resolve-IsolatedOverridePath $programs "VIEWR_START_MENU_DIR" -Directory
        }
        $shortcutPath = Join-Path $programs "viewr.lnk"
        if (Test-Path -LiteralPath $shortcutPath -PathType Leaf) {
            $shortcutItem = Get-Item -LiteralPath $shortcutPath -Force
            if ($shortcutItem.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                Stop-Install "refusing to inspect a reparse-point Start menu shortcut"
            }
            $shell = New-Object -ComObject WScript.Shell
            $shortcut = $shell.CreateShortcut($shortcutPath)
            $expected = [IO.Path]::GetFullPath((Join-Path $InstallDir "viewr.exe"))
            $targetPath = ""
            if (-not [string]::IsNullOrWhiteSpace($shortcut.TargetPath)) {
                $targetPath = [IO.Path]::GetFullPath($shortcut.TargetPath)
            }
            if ($targetPath -ieq $expected) {
                Remove-Item -LiteralPath $shortcutPath -Force
                $removed = $true
            }
        }
    }
    if ($removed) {
        Write-Host "Removed viewr from $InstallDir"
    }
    else {
        Write-Host "viewr is not installed"
    }
    return
}

$tlsProtocols = [Net.SecurityProtocolType]::Tls12
if ([Enum]::GetNames([Net.SecurityProtocolType]) -contains "Tls13") {
    $tlsProtocols = $tlsProtocols -bor [Net.SecurityProtocolType]::Tls13
}
[Net.ServicePointManager]::SecurityProtocol = $tlsProtocols
$headers = @{
    Accept = "application/vnd.github+json"
    "User-Agent" = "viewr-installer"
    "X-GitHub-Api-Version" = "2022-11-28"
}
# CI and maintainers may set GITHUB_TOKEN or GH_TOKEN so release lookups use the
# authenticated GitHub API quota. Tokens are never printed.
$apiToken = $env:GITHUB_TOKEN
if ([string]::IsNullOrWhiteSpace($apiToken)) {
    $apiToken = $env:GH_TOKEN
}
if (-not [string]::IsNullOrWhiteSpace($apiToken)) {
    $headers["Authorization"] = "Bearer $apiToken"
}

# Maintainers and CI pass -LocalRelease, or set VIEWR_LOCAL_RELEASE, to an absolute
# directory that already holds one verified archive and its sidecar. Checksum,
# manifest, version, and doctor checks still run. An empty value keeps the download.
if ([string]::IsNullOrWhiteSpace($LocalRelease) -and -not [string]::IsNullOrWhiteSpace($env:VIEWR_LOCAL_RELEASE)) {
    $LocalRelease = $env:VIEWR_LOCAL_RELEASE
}
$usingLocalRelease = -not [string]::IsNullOrWhiteSpace($LocalRelease)
$localRoot = $null
if ($usingLocalRelease) {
    if ($Version -eq "latest") {
        Stop-Install "a local release requires an explicit Version"
    }
    if (-not [IO.Path]::IsPathRooted($LocalRelease)) {
        Stop-Install "LocalRelease must be an absolute path"
    }
    $localRoot = [IO.Path]::GetFullPath($LocalRelease)
    if (-not (Test-Path -LiteralPath $localRoot -PathType Container)) {
        Stop-Install "LocalRelease is not an existing directory"
    }
    $localItem = Get-Item -LiteralPath $localRoot -Force
    if ($localItem.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        Stop-Install "LocalRelease must be a regular directory"
    }
    $tag = if ($Version.StartsWith("v", [StringComparison]::Ordinal)) { $Version } else { "v$Version" }
    if ($tag -cnotmatch '\Av(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)([-+][0-9A-Za-z.-]+)?\z') {
        Stop-Install "local release tag is not a supported semantic version"
    }
    $releaseVersion = $tag.Substring(1)
    $archiveName = "viewr-$releaseVersion-$target.zip"
    $checksumName = "$archiveName.sha256"
}
else {
    $requestedTag = $null
    if ($Version -ne "latest") {
        $requestedTag = if ($Version.StartsWith("v", [StringComparison]::Ordinal)) { $Version } else { "v$Version" }
        if ($requestedTag -cnotmatch '\Av(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)([-+][0-9A-Za-z.-]+)?\z') {
            Stop-Install "requested release tag is not a supported semantic version"
        }
    }
    try {
        if ($Version -eq "latest") {
            $releaseJson = Invoke-HttpsRequest -Uri "$apiBase/releases/latest" -Headers $headers -MaxBytes 4194304
        }
        else {
            $releaseJson = Invoke-HttpsRequest -Uri "$apiBase/releases/tags/$requestedTag" -Headers $headers -MaxBytes 4194304
        }
        $release = $releaseJson | ConvertFrom-Json
    }
    catch {
        $detail = Format-ReleaseLookupFailure $_
        Stop-Install "could not resolve the selected official GitHub release ($detail)"
    }

    $tag = [string]$release.tag_name
    $tagPattern = if ($Version -eq "latest") {
        '\Av(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\z'
    }
    else {
        '\Av(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)([-+][0-9A-Za-z.-]+)?\z'
    }
    if ($tag -cnotmatch $tagPattern) {
        Stop-Install "GitHub returned an invalid release tag"
    }
    if ([bool]$release.draft -or [bool]$release.prerelease) {
        Stop-Install "the selected release is not a published stable release"
    }
    if ($null -ne $requestedTag -and $tag -cne $requestedTag) {
        Stop-Install "GitHub returned a release other than the requested version"
    }
    $releaseVersion = $tag.Substring(1)
    $archiveName = "viewr-$releaseVersion-$target.zip"
    $checksumName = "$archiveName.sha256"
    $expectedDownloadPrefix = "$releaseBase/download/$tag/"
    $archiveAsset = @($release.assets | Where-Object { $_.name -ceq $archiveName })
    $checksumAsset = @($release.assets | Where-Object { $_.name -ceq $checksumName })
    if ($archiveAsset.Count -ne 1 -or $checksumAsset.Count -ne 1) {
        Stop-Install "the release does not contain exactly one Windows archive and checksum"
    }
    foreach ($asset in @($archiveAsset[0], $checksumAsset[0])) {
        $expectedAssetUrl = "$expectedDownloadPrefix$([string]$asset.name)"
        if ([string]$asset.browser_download_url -cne $expectedAssetUrl) {
            Stop-Install "GitHub returned an unexpected release asset URL"
        }
    }
}

$temporary = Join-Path ([IO.Path]::GetTempPath()) ("viewr-install-" + [Guid]::NewGuid().ToString("N"))
[IO.Directory]::CreateDirectory($temporary) | Out-Null
try {
    $archivePath = Join-Path $temporary $archiveName
    $checksumPath = Join-Path $temporary $checksumName
    if ($usingLocalRelease) {
        Write-Host "Reading local viewr $releaseVersion for Windows x64..."
        $localArchive = Join-Path $localRoot $archiveName
        $localChecksum = Join-Path $localRoot $checksumName
        foreach ($required in @($localArchive, $localChecksum)) {
            if (-not (Test-Path -LiteralPath $required -PathType Leaf) -or
                ((Get-Item -LiteralPath $required -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                Stop-Install "local release is missing a regular file: $required"
            }
        }
        Copy-Item -LiteralPath $localArchive -Destination $archivePath
        Copy-Item -LiteralPath $localChecksum -Destination $checksumPath
    }
    else {
        Write-Host "Downloading viewr $releaseVersion for Windows x64..."
        Invoke-HttpsRequest -Uri $archiveAsset[0].browser_download_url -OutFile $archivePath -MaxBytes 268435456 | Out-Null
        Invoke-HttpsRequest -Uri $checksumAsset[0].browser_download_url -OutFile $checksumPath -MaxBytes 4096 | Out-Null
    }

    $checksumText = [IO.File]::ReadAllText($checksumPath).Replace("`r", "")
    $checksumMatch = [regex]::Match(
        $checksumText,
        "\A([0-9a-f]{64})  $([regex]::Escape($archiveName))`n\z",
        [Text.RegularExpressions.RegexOptions]::CultureInvariant
    )
    if (-not $checksumMatch.Success) {
        Stop-Install "release checksum has an invalid format"
    }
    if ((Get-Sha256 $archivePath) -cne $checksumMatch.Groups[1].Value) {
        Stop-Install "release archive checksum mismatch"
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $prefix = "viewr-$releaseVersion-$target"
    $extractRoot = Join-Path $temporary "extract"
    [IO.Directory]::CreateDirectory($extractRoot) | Out-Null
    $extractRootFull = [IO.Path]::GetFullPath($extractRoot)
    if (-not $extractRootFull.EndsWith([IO.Path]::DirectorySeparatorChar)) {
        $extractRootFull += [IO.Path]::DirectorySeparatorChar
    }
    $archive = [IO.Compression.ZipFile]::OpenRead($archivePath)
    try {
        $entries = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
        $maxUncompressedBytes = [int64]268435456
        $totalUncompressedBytes = [int64]0
        foreach ($entry in $archive.Entries) {
            $name = $entry.FullName
            if (-not $entries.Add($name)) {
                Stop-Install "release archive contains a duplicate path"
            }
            $relativeArchivePath = if ($name.StartsWith("$prefix/", [StringComparison]::Ordinal)) {
                $name.Substring($prefix.Length + 1)
            }
            else {
                ""
            }
            $archiveSegments = @($relativeArchivePath.Split('/'))
            $unixMode = (($entry.ExternalAttributes -shr 16) -band 0xF000)
            if ([string]::IsNullOrWhiteSpace($entry.Name) -or
                [string]::IsNullOrWhiteSpace($relativeArchivePath) -or
                $name.Contains("\") -or $name.Contains(":") -or
                $unixMode -eq 0xA000 -or
                @($archiveSegments | Where-Object { $_ -in @("", ".", "..") }).Count -ne 0) {
                Stop-Install "release archive contains an unsafe path"
            }
            if ($entry.Length -lt 0) {
                Stop-Install "release archive contains an entry with an invalid size"
            }
            $totalUncompressedBytes += [int64]$entry.Length
            if ($totalUncompressedBytes -gt $maxUncompressedBytes) {
                Stop-Install "release archive exceeds uncompressed size limits"
            }
        }
        $extractedBytes = [int64]0
        $copyBuffer = New-Object byte[] 65536
        foreach ($entry in $archive.Entries) {
            $relativeDestination = $entry.FullName.Replace('/', [IO.Path]::DirectorySeparatorChar)
            $destinationPath = [IO.Path]::GetFullPath((Join-Path $extractRoot $relativeDestination))
            if (-not $destinationPath.StartsWith($extractRootFull, [StringComparison]::OrdinalIgnoreCase)) {
                Stop-Install "release archive contains an unsafe path"
            }
            $destinationDir = [IO.Path]::GetDirectoryName($destinationPath)
            if (-not [string]::IsNullOrEmpty($destinationDir)) {
                [IO.Directory]::CreateDirectory($destinationDir) | Out-Null
            }
            $inStream = $entry.Open()
            try {
                $outStream = [IO.File]::Create($destinationPath)
                try {
                    while (($read = $inStream.Read($copyBuffer, 0, $copyBuffer.Length)) -gt 0) {
                        $extractedBytes += [int64]$read
                        if ($extractedBytes -gt $maxUncompressedBytes) {
                            Stop-Install "release archive exceeds uncompressed size limits"
                        }
                        $outStream.Write($copyBuffer, 0, $read)
                    }
                }
                finally {
                    $outStream.Dispose()
                }
            }
            finally {
                $inStream.Dispose()
            }
        }
    }
    finally {
        $archive.Dispose()
    }

    $sourceRoot = Join-Path $extractRoot $prefix
    $manifestPath = Join-Path $sourceRoot "release-manifest.json"
    foreach ($required in @(
        "bin\viewr.exe",
        "bin\viewr-decode.exe",
        "LICENSE",
        "NOTICE",
        "README.md",
        "THIRD_PARTY_LICENSES.txt",
        "release-manifest.json"
    )) {
        $requiredPath = Join-Path $sourceRoot $required
        if (-not (Test-Path -LiteralPath $requiredPath -PathType Leaf) -or
            ((Get-Item -LiteralPath $requiredPath -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Stop-Install "release archive is missing a required regular file: $required"
        }
    }

    try {
        $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    }
    catch {
        Stop-Install "release manifest is not valid JSON"
    }
    if ($manifest.package_name -cne "viewr" -or
        $manifest.version -cne $releaseVersion -or
        $manifest.target -cne $target) {
        Stop-Install "release manifest identity does not match the selected release"
    }
    $manifestPaths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $expectedArchivePaths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $expectedArchivePaths.Add("$prefix/release-manifest.json") | Out-Null
    foreach ($record in @($manifest.files)) {
        $relative = [string]$record.path
        $segments = @($relative.Split('/'))
        $recordProperties = @($record.PSObject.Properties.Name)
        $expectedMode = if ($relative.StartsWith("bin/", [StringComparison]::Ordinal)) { "0755" } else { "0644" }
        if ([string]::IsNullOrWhiteSpace($relative) -or
            $relative.Contains("\") -or $relative.Contains(":") -or
            @($segments | Where-Object { $_ -in @("", ".", "..") }).Count -ne 0 -or
            $recordProperties.Count -ne 4 -or
            @($recordProperties | Where-Object { $_ -notin @("mode", "path", "sha256", "size") }).Count -ne 0 -or
            [string]$record.mode -cne $expectedMode -or
            [string]$record.sha256 -cnotmatch '\A[0-9a-f]{64}\z' -or
            ($record.size -isnot [int] -and $record.size -isnot [long]) -or
            [int64]$record.size -lt 0 -or
            -not $manifestPaths.Add($relative)) {
            Stop-Install "release manifest contains an unsafe or duplicate path"
        }
        $expectedArchivePaths.Add("$prefix/$relative") | Out-Null
        $payload = Join-Path $sourceRoot ($relative.Replace('/', [IO.Path]::DirectorySeparatorChar))
        if (-not (Test-Path -LiteralPath $payload -PathType Leaf)) {
            Stop-Install "release manifest names a missing file"
        }
        $payloadItem = Get-Item -LiteralPath $payload -Force
        if (($payloadItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
            $payloadItem.Length -ne [int64]$record.size -or
            (Get-Sha256 $payload) -cne [string]$record.sha256) {
            Stop-Install "release manifest verification failed for $relative"
        }
    }
    if ($manifestPaths.Count -eq 0 -or -not $entries.SetEquals($expectedArchivePaths)) {
        Stop-Install "release archive file set does not match its manifest"
    }

    $installParent = Split-Path -Parent $InstallDir
    [IO.Directory]::CreateDirectory($installParent) | Out-Null
    if (Test-Path -LiteralPath $InstallDir) {
        $existing = Get-Item -LiteralPath $InstallDir -Force
        if (-not $existing.PSIsContainer -or ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Stop-Install "existing install path is not a regular directory"
        }
        $marker = Join-Path $InstallDir ".viewr-install.json"
        if (-not (Test-Path -LiteralPath $marker -PathType Leaf)) {
            $legacyNames = @(Get-ChildItem -LiteralPath $InstallDir -Force | ForEach-Object { $_.Name })
            $unexpected = @($legacyNames | Where-Object { $_ -notin @("viewr.exe", "viewr-decode.exe") })
            if ($unexpected.Count -ne 0 -or
                -not (Test-Path -LiteralPath (Join-Path $InstallDir "viewr.exe") -PathType Leaf) -or
                -not (Test-Path -LiteralPath (Join-Path $InstallDir "viewr-decode.exe") -PathType Leaf)) {
                Stop-Install "refusing to replace an installation not owned by the viewr installer"
            }
            foreach ($legacyName in @("viewr.exe", "viewr-decode.exe")) {
                if ((Get-Item -LiteralPath (Join-Path $InstallDir $legacyName) -Force).Attributes -band
                    [IO.FileAttributes]::ReparsePoint) {
                    Stop-Install "legacy installation contains a linked executable"
                }
            }
        }
        else {
            $markerItem = Get-Item -LiteralPath $marker -Force
            if ($markerItem.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                Stop-Install "existing installer ownership marker is not a regular file"
            }
            try {
                $ownership = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json
            }
            catch {
                Stop-Install "existing installer ownership marker is invalid"
            }
            $ownerRepo = if ($null -ne $ownership -and $ownership.PSObject.Properties["repository"]) {
                [string]$ownership.repository
            } else {
                ""
            }
            if ($ownerRepo -cne $repository) {
                Stop-Install "refusing to replace an installation with a foreign ownership marker"
            }
            $allowedNames = @(
                ".viewr-install.json",
                "viewr.exe",
                "viewr-decode.exe",
                "LICENSE",
                "NOTICE",
                "README.md",
                "THIRD_PARTY_LICENSES.txt",
                "release-manifest.json"
            )
            foreach ($child in @(Get-ChildItem -LiteralPath $InstallDir -Force)) {
                if ($child.PSIsContainer -or
                    ($child.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                    $child.Name -notin $allowedNames) {
                    Stop-Install "installer-owned directory contains an unexpected path: $($child.Name)"
                }
            }
        }
    }

    $stage = Join-Path $installParent ("viewr.installing." + [Guid]::NewGuid().ToString("N"))
    $backup = Join-Path $installParent ("viewr.backup." + [Guid]::NewGuid().ToString("N"))
    [IO.Directory]::CreateDirectory($stage) | Out-Null
    try {
        Copy-Item -LiteralPath (Join-Path $sourceRoot "bin\viewr.exe") -Destination $stage
        Copy-Item -LiteralPath (Join-Path $sourceRoot "bin\viewr-decode.exe") -Destination $stage
        foreach ($document in @("LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.txt", "README.md", "release-manifest.json")) {
            Copy-Item -LiteralPath (Join-Path $sourceRoot $document) -Destination $stage
        }
        $markerObject = [ordered]@{
            repository = $repository
            version = $releaseVersion
            target = $target
        }
        [IO.File]::WriteAllText(
            (Join-Path $stage ".viewr-install.json"),
            (($markerObject | ConvertTo-Json -Compress) + "`n"),
            [Text.UTF8Encoding]::new($false)
        )

        $stagedVersion = Invoke-ViewrProbe `
            (Join-Path $stage "viewr.exe") `
            "--version" `
            "staged binary did not report its version"
        if ($stagedVersion -cne "viewr $releaseVersion") {
            Stop-Install "staged binary version does not match the selected release"
        }
        $null = Invoke-ViewrProbe `
            (Join-Path $stage "viewr.exe") `
            "doctor" `
            "staged binaries did not pass viewr doctor"

        $hadPrevious = Test-Path -LiteralPath $InstallDir
        if ($hadPrevious) {
            # NTFS forbids renaming a directory that holds a running executable
            # (such as during `viewr update`), while allowing individual files
            # to be moved to a sibling backup directory on the same volume.
            [void][IO.Directory]::CreateDirectory($backup)
            $movedBack = [Collections.Generic.List[string]]::new()
            $installedNew = [Collections.Generic.List[string]]::new()
            try {
                foreach ($existing in Get-ChildItem -LiteralPath $InstallDir -Force) {
                    $dest = Join-Path $backup $existing.Name
                    Move-Item -LiteralPath $existing.FullName -Destination $dest -Force
                    $movedBack.Add($existing.Name)
                }
                foreach ($entry in Get-ChildItem -LiteralPath $stage -Force) {
                    $dest = Join-Path $InstallDir $entry.Name
                    Move-Item -LiteralPath $entry.FullName -Destination $dest -Force
                    $installedNew.Add($entry.Name)
                }
            }
            catch {
                $rollbackFailures = [Collections.Generic.List[string]]::new()
                foreach ($name in $installedNew) {
                    $placed = Join-Path $InstallDir $name
                    if (Test-Path -LiteralPath $placed) {
                        try {
                            Remove-Item -LiteralPath $placed -Force -Recurse -ErrorAction Stop
                        }
                        catch {
                            $rollbackFailures.Add("remove $name")
                        }
                    }
                }
                foreach ($name in $movedBack) {
                    $saved = Join-Path $backup $name
                    $restored = Join-Path $InstallDir $name
                    if ((Test-Path -LiteralPath $saved) -and -not (Test-Path -LiteralPath $restored)) {
                        try {
                            Move-Item -LiteralPath $saved -Destination $restored -Force -ErrorAction Stop
                        }
                        catch {
                            $rollbackFailures.Add("restore $name")
                        }
                    }
                }
                if ($rollbackFailures.Count -gt 0) {
                    Write-Warning "Rollback could not finish ($($rollbackFailures -join ', ')); inspect $backup and $InstallDir."
                }
                elseif ((Test-Path -LiteralPath $backup) -and
                    @(Get-ChildItem -LiteralPath $backup -Force -ErrorAction SilentlyContinue).Count -eq 0) {
                    try {
                        Remove-DirectoryWithRetry $backup
                    }
                    catch {
                        Write-Warning "The empty backup directory remains at $backup and can be removed after inspection."
                    }
                }
                throw
            }
            try {
                Remove-DirectoryWithRetry $stage
            }
            catch {
                Write-Warning "The empty staging directory remains at $stage and can be removed after inspection."
            }
        }
        else {
            Move-Item -LiteralPath $stage -Destination $InstallDir
        }
        if ($hadPrevious -and (Test-Path -LiteralPath $backup)) {
            try {
                foreach ($oldItem in Get-ChildItem -LiteralPath $backup -Force -ErrorAction SilentlyContinue) {
                    try {
                        Remove-Item -LiteralPath $oldItem.FullName -Recurse -Force -ErrorAction Stop
                    }
                    catch {
                        # A running viewr.exe stays locked until exit; remove unlocked siblings first.
                    }
                }
                if (@(Get-ChildItem -LiteralPath $backup -Force -ErrorAction SilentlyContinue).Count -eq 0) {
                    Remove-DirectoryWithRetry $backup
                }
                else {
                    Write-Warning "The previous installer-owned directory remains at $backup and can be removed after closing viewr."
                }
            }
            catch {
                Write-Warning "The previous installer-owned directory remains at $backup and can be removed after inspection."
            }
        }
    }
    catch {
        if (Test-Path -LiteralPath $stage) {
            try {
                Remove-DirectoryWithRetry $stage
            }
            catch {
                Write-Warning "The staging directory remains at $stage and can be removed after inspection."
            }
        }
        throw
    }

    if (-not $NoPath) {
        $pathFile = $env:VIEWR_USER_PATH_FILE
        if (-not [string]::IsNullOrWhiteSpace($pathFile)) {
            $pathFile = Resolve-IsolatedOverridePath $pathFile "VIEWR_USER_PATH_FILE"
            $userPath = ""
            if (Test-Path -LiteralPath $pathFile -PathType Leaf) {
                $userPath = [IO.File]::ReadAllText($pathFile)
            }
            $target = $InstallDir.Trim().TrimEnd('\', '/')
            $segments = @($userPath -split ';' | ForEach-Object { $_.Trim() } | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
            if (-not ($segments | Where-Object { $_.TrimEnd('\', '/') -ieq $target })) {
                $updatedPath = (($segments + $InstallDir) -join ';')
                [IO.File]::WriteAllText(
                    $pathFile,
                    $updatedPath,
                    [Text.UTF8Encoding]::new($false)
                )
            }
        }
        else {
            $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
            $target = $InstallDir.Trim().TrimEnd('\', '/')
            $segments = @($userPath -split ';' | ForEach-Object { $_.Trim() } | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
            if (-not ($segments | Where-Object { $_.TrimEnd('\', '/') -ieq $target })) {
                $updatedPath = (($segments + $InstallDir) -join ';')
                [Environment]::SetEnvironmentVariable("Path", $updatedPath, "User")
            }
            if (-not (($env:Path -split ';') | Where-Object { $_.Trim().TrimEnd('\', '/') -ieq $target })) {
                $env:Path = "$InstallDir;$env:Path"
            }
        }
    }

    if (-not $NoShortcut) {
        try {
            $programs = $env:VIEWR_START_MENU_DIR
            if ([string]::IsNullOrWhiteSpace($programs)) {
                $programs = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
            }
            else {
                $programs = Resolve-IsolatedOverridePath $programs "VIEWR_START_MENU_DIR" -Directory
            }
            $shortcutPath = Join-Path $programs "viewr.lnk"
            if (Test-Path -LiteralPath $shortcutPath) {
                $existingShortcut = Get-Item -LiteralPath $shortcutPath -Force
                if ($existingShortcut.PSIsContainer -or
                    ($existingShortcut.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
                    Stop-Install "existing Start menu shortcut path is not a regular file"
                }
            }
            $shell = New-Object -ComObject WScript.Shell
            $shortcut = $shell.CreateShortcut($shortcutPath)
            $shortcut.TargetPath = Join-Path $InstallDir "viewr.exe"
            $shortcut.WorkingDirectory = $InstallDir
            $shortcut.IconLocation = Join-Path $InstallDir "viewr.exe"
            $shortcut.Save()
        }
        catch {
            Write-Warning "viewr was installed, but the Start menu shortcut could not be created."
        }
    }

    $installedVersion = Invoke-ViewrProbe `
        (Join-Path $InstallDir "viewr.exe") `
        "--version" `
        "installed binary did not report its version"
    if ($installedVersion -cne "viewr $releaseVersion") {
        Stop-Install "installed binary version does not match the selected release"
    }
    Write-Host "Installed $installedVersion in $InstallDir"
    Write-Host "Run viewr from PowerShell or the Start menu."
    Write-Host "Updates are explicit: run viewr update (or rerun this installer). viewr performs no background checks."
}
finally {
    if (Test-Path -LiteralPath $temporary) {
        try {
            Remove-DirectoryWithRetry $temporary
        }
        catch {
            Write-Warning "Temporary installer files remain at $temporary and can be removed after inspection."
        }
    }
}
