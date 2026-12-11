$PluginVersionLine = [regex]'(?ms)(^\[package\][^\S\r\n]*\r?\n(?:(?!^\[).)*?^version[ \t]*=[ \t]*")([^"\r\n]+)(")'
$PluginManifestVersion = [regex]'(?m)^([ \t]*"version"[ \t]*:[ \t]*")([^"\r\n]+)(")'
$PluginSourceRecord = [regex]'(?m)^metadata\.lumi\.package-source = "([0-9a-f]{64})"\r?\n'
$PluginUtf8 = [Text.UTF8Encoding]::new($false)

function Get-PluginSourceHash($PluginDir, $SdkDir, $CargoText, $ManifestText) {
    $Sources = [Collections.Generic.SortedDictionary[string, byte[]]]::new([StringComparer]::Ordinal)
    $VersionlessCargo = $PluginVersionLine.Replace($PluginSourceRecord.Replace($CargoText, ''), '${1}VERSION${3}', 1)
    $VersionlessManifest = $PluginManifestVersion.Replace($ManifestText, '${1}VERSION${3}', 1)
    $Sources.Add('Cargo.toml', $PluginUtf8.GetBytes($VersionlessCargo.Replace("`r`n", "`n")))
    $Sources.Add('manifest.json', $PluginUtf8.GetBytes($VersionlessManifest.Replace("`r`n", "`n")))

    foreach ($SourceGroup in @(
        @{ Base = $PluginDir; Prefix = ''; Paths = @('src', 'ui', 'assets', 'build.rs') },
        @{ Base = $SdkDir; Prefix = 'sdk/'; Paths = @('src', 'Cargo.toml') }
    )) {
        foreach ($Relative in $SourceGroup.Paths) {
            $Path = Join-Path $SourceGroup.Base $Relative
            if (-not (Test-Path -LiteralPath $Path)) { continue }
            foreach ($File in Get-ChildItem -LiteralPath $Path -Recurse -File) {
                $Key = $SourceGroup.Prefix + $File.FullName.Substring($SourceGroup.Base.Length + 1).Replace('\', '/')
                $Bytes = if ($File.Extension -in '.rs', '.slint', '.toml', '.json', '.svg', '.txt', '.css', '.js', '.html') {
                    $PluginUtf8.GetBytes([IO.File]::ReadAllText($File.FullName).Replace("`r`n", "`n"))
                } else {
                    [IO.File]::ReadAllBytes($File.FullName)
                }
                $Sources.Add($Key, [byte[]]$Bytes)
            }
        }
    }
    $Sha = [Security.Cryptography.SHA256]::Create()
    try {
        $Entries = foreach ($Item in $Sources.GetEnumerator()) {
            $FileHash = [BitConverter]::ToString($Sha.ComputeHash($Item.Value)).Replace('-', '')
            "$($Item.Key)`0$FileHash"
        }
        $Bytes = $PluginUtf8.GetBytes(($Entries -join "`n"))
        [BitConverter]::ToString($Sha.ComputeHash($Bytes)).Replace('-', '').ToLowerInvariant()
    } finally {
        $Sha.Dispose()
    }
}

function New-PluginVersionPlan($PluginDir, $SdkDir, $VersionBump = "Auto") {
    $CargoPath = Join-Path $PluginDir 'Cargo.toml'
    $ManifestPath = Join-Path $PluginDir 'manifest.json'
    $Cargo = [IO.File]::ReadAllText($CargoPath)
    $Manifest = [IO.File]::ReadAllText($ManifestPath)
    $CargoMatch = $PluginVersionLine.Match($Cargo)
    $ManifestMatch = $PluginManifestVersion.Match($Manifest)
    $Version = $CargoMatch.Groups[2].Value
    $ManifestData = $Manifest | ConvertFrom-Json
    if ($Version -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' -or
        $Version -ne $ManifestMatch.Groups[2].Value -or $Version -ne $ManifestData.version) {
        throw "Cargo.toml 与 manifest.json 必须使用相同的三段版本号：$PluginDir"
    }
    $Fingerprint = Get-PluginSourceHash $PluginDir $SdkDir $Cargo $Manifest
    $Previous = $PluginSourceRecord.Match($Cargo)
    $Number = [version]$Version
    $Changed = $Previous.Success -and $Previous.Groups[1].Value -ne $Fingerprint
    $Targets = @{
        Major = "$($Number.Major + 1).0.0"
        Minor = "$($Number.Major).$($Number.Minor + 1).0"
        Patch = "$($Number.Major).$($Number.Minor).$($Number.Build + 1)"
    }
    $Targets.Auto = if ($Changed) { $Targets.Patch } else { $Version }
    $Next = $Targets[$VersionBump]
    $NewCargo = $PluginVersionLine.Replace($PluginSourceRecord.Replace($Cargo, ''), ('${1}' + $Next + '${3}'), 1)
    $AfterVersion = $PluginVersionLine.Match($NewCargo)
    $EndOfLine = if ($Cargo.Contains("`r`n")) { "`r`n" } else { "`n" }
    $NewCargo = $NewCargo.Insert($AfterVersion.Index + $AfterVersion.Length, "$EndOfLine" + 'metadata.lumi.package-source = "' + $Fingerprint + '"')
    $NewManifest = $PluginManifestVersion.Replace($Manifest, ('${1}' + $Next + '${3}'), 1)
    @{
        PluginDir = $PluginDir
        SdkDir = $SdkDir
        Name = $ManifestData.id
        DisplayName = $ManifestData.name
        Previous = $Version
        Version = $Next
        Targets = $Targets
        Fingerprint = $Fingerprint
        Files = @(
            @{ Path = $CargoPath; Before = $Cargo; After = $NewCargo },
            @{ Path = $ManifestPath; Before = $Manifest; After = $NewManifest }
        )
    }
}
