<#
.SYNOPSIS
Validate the Kenney UI skin assets under data/ui/kenney.

.DESCRIPTION
Checks four things, all listed in data/ui/README.md:
  1. every expected file exists (and no unexpected file is committed);
  2. every PNG is a real PNG with the expected pixel size;
  3. file names follow the Kenney naming rule (ASCII, no spaces);
  4. no two packs contribute the same base file name.

The expected table mirrors the mapping table in data/ui/README.md; update both
together when adding or replacing an asset. Only the PNG header is parsed, so
no image library is required.

.EXAMPLE
pwsh -File tools/check_ui_assets.ps1
#>
[CmdletBinding()]
param(
    [string]$Root = (Join-Path $PSScriptRoot '..\data\ui\kenney')
)

$ErrorActionPreference = 'Stop'

# Expected files: path relative to $Root, pixel width, pixel height.
$expected = @(
    @{ Path = 'adventure/banner_hanging.png';           Width = 256; Height = 64 },
    @{ Path = 'adventure/banner_modern.png';            Width = 256; Height = 48 },
    @{ Path = 'adventure/panel_border_brown.png';       Width = 64;  Height = 64 },
    @{ Path = 'adventure/scrollbar_brown.png';          Width = 16;  Height = 64 },
    @{ Path = 'adventure/scrollbar_grey.png';           Width = 16;  Height = 64 },

    @{ Path = 'rpg-expansion/panel_brown.png';          Width = 100; Height = 100 },
    @{ Path = 'rpg-expansion/panelInset_brown.png';     Width = 93;  Height = 94 },
    @{ Path = 'rpg-expansion/panelInset_beige.png';     Width = 93;  Height = 94 },

    @{ Path = 'rpg-expansion/buttonLong_brown.png';         Width = 190; Height = 49 },
    @{ Path = 'rpg-expansion/buttonLong_brown_pressed.png'; Width = 190; Height = 45 },
    @{ Path = 'rpg-expansion/buttonLong_beige.png';         Width = 190; Height = 49 },
    @{ Path = 'rpg-expansion/buttonLong_beige_pressed.png'; Width = 190; Height = 45 },
    @{ Path = 'rpg-expansion/buttonLong_grey.png';          Width = 190; Height = 49 },
    @{ Path = 'rpg-expansion/buttonLong_grey_pressed.png';  Width = 190; Height = 45 },

    @{ Path = 'rpg-expansion/buttonSquare_brown.png';         Width = 45; Height = 49 },
    @{ Path = 'rpg-expansion/buttonSquare_brown_pressed.png'; Width = 45; Height = 45 },
    @{ Path = 'rpg-expansion/buttonSquare_beige.png';         Width = 45; Height = 49 },
    @{ Path = 'rpg-expansion/buttonSquare_grey.png';          Width = 45; Height = 49 },

    @{ Path = 'rpg-expansion/barBack_horizontalLeft.png';  Width = 9;  Height = 18 },
    @{ Path = 'rpg-expansion/barBack_horizontalMid.png';   Width = 18; Height = 18 },
    @{ Path = 'rpg-expansion/barBack_horizontalRight.png'; Width = 9;  Height = 18 },

    @{ Path = 'rpg-expansion/barRed_horizontalLeft.png';   Width = 9;  Height = 18 },
    @{ Path = 'rpg-expansion/barRed_horizontalMid.png';    Width = 18; Height = 18 },
    @{ Path = 'rpg-expansion/barRed_horizontalRight.png';  Width = 9;  Height = 18 },

    @{ Path = 'rpg-expansion/barBlue_horizontalLeft.png';  Width = 9;  Height = 18 },
    @{ Path = 'rpg-expansion/barBlue_horizontalBlue.png';  Width = 18; Height = 18 },
    @{ Path = 'rpg-expansion/barBlue_horizontalRight.png'; Width = 9;  Height = 18 },

    @{ Path = 'rpg-expansion/barYellow_horizontalLeft.png';  Width = 9;  Height = 18 },
    @{ Path = 'rpg-expansion/barYellow_horizontalMid.png';   Width = 18; Height = 18 },
    @{ Path = 'rpg-expansion/barYellow_horizontalRight.png'; Width = 9;  Height = 18 },

    @{ Path = 'rpg-expansion/iconCheck_beige.png';       Width = 16; Height = 15 },
    @{ Path = 'rpg-expansion/iconCross_beige.png';       Width = 16; Height = 15 },
    @{ Path = 'rpg-expansion/iconCircle_beige.png';      Width = 17; Height = 17 },

    @{ Path = 'rpg-expansion/cursorGauntlet_blue.png';   Width = 30; Height = 30 },
    @{ Path = 'rpg-expansion/cursorSword_silver.png';    Width = 34; Height = 37 },
    @{ Path = 'rpg-expansion/cursorHand_blue.png';       Width = 27; Height = 28 }
)

$licenseFiles = @('adventure/LICENSE.txt', 'rpg-expansion/LICENSE.txt')

$failures = New-Object System.Collections.Generic.List[string]
$prefix = '[ui-assets]'

function Add-Failure([string]$Message) {
    $script:failures.Add($Message) | Out-Null
    Write-Output "$prefix FAIL $Message"
}

function Read-PngSize([string]$Path) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 24) { return $null }
    $signature = @(0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
    for ($i = 0; $i -lt 8; $i++) {
        if ($bytes[$i] -ne $signature[$i]) { return $null }
    }
    # IHDR payload: width and height are big-endian uint32 at offsets 16 and 20.
    $width = ([int]$bytes[16] -shl 24) -bor ([int]$bytes[17] -shl 16) -bor ([int]$bytes[18] -shl 8) -bor [int]$bytes[19]
    $height = ([int]$bytes[20] -shl 24) -bor ([int]$bytes[21] -shl 16) -bor ([int]$bytes[22] -shl 8) -bor [int]$bytes[23]
    return [pscustomobject]@{ Width = $width; Height = $height }
}

$rootPath = [System.IO.Path]::GetFullPath($Root)
if (-not (Test-Path -LiteralPath $rootPath -PathType Container)) {
    Add-Failure "directory not found: $rootPath"
    Write-Output "$prefix RESULT fail (0 checks)"
    exit 1
}

$expectedPaths = @($expected | ForEach-Object { $_.Path })
$discovered = @{}
foreach ($item in $expected) {
    $full = Join-Path $rootPath ($item.Path -replace '/', [System.IO.Path]::DirectorySeparatorChar)
    if (-not (Test-Path -LiteralPath $full -PathType Leaf)) {
        Add-Failure "missing: $($item.Path)"
        continue
    }
    $discovered[$item.Path] = $true

    $name = Split-Path -Leaf $item.Path
    if ($name -notmatch '^[A-Za-z][A-Za-z0-9_]*\.png$') {
        Add-Failure "bad name (ASCII letters/digits/underscore only): $($item.Path)"
    }

    $size = Read-PngSize $full
    if ($null -eq $size) {
        Add-Failure "not a PNG: $($item.Path)"
        continue
    }
    if ($size.Width -ne $item.Width -or $size.Height -ne $item.Height) {
        Add-Failure "size: $($item.Path) expected $($item.Width)x$($item.Height), got $($size.Width)x$($size.Height)"
    }
}

foreach ($license in $licenseFiles) {
    $full = Join-Path $rootPath ($license -replace '/', [System.IO.Path]::DirectorySeparatorChar)
    if (-not (Test-Path -LiteralPath $full -PathType Leaf)) {
        Add-Failure "missing: $license"
        continue
    }
    $discovered[$license] = $true
    if (-not (Select-String -LiteralPath $full -Pattern 'CC0' -Quiet)) {
        Add-Failure "license does not mention CC0: $license"
    }
}

# Unexpected files (treat '\' and '/' the same).
$allowed = @($expectedPaths) + @($licenseFiles)
foreach ($file in Get-ChildItem -LiteralPath $rootPath -Recurse -File) {
    $relative = $file.FullName.Substring($rootPath.Length + 1) -replace '\\', '/'
    if ($allowed -notcontains $relative) {
        Add-Failure "unexpected file: $relative"
    }
}

# Duplicate base file names across the two packs (case-insensitive).
$groups = Get-ChildItem -LiteralPath $rootPath -Recurse -File -Filter '*.png' |
    Group-Object { $_.Name.ToLowerInvariant() } |
    Where-Object { $_.Count -gt 1 }
foreach ($group in $groups) {
    $paths = ($group.Group | ForEach-Object { $_.FullName.Substring($rootPath.Length + 1) }) -join ', '
    Add-Failure "duplicate base name '$($group.Name)': $paths"
}

$checked = $expected.Count + $licenseFiles.Count
if ($failures.Count -gt 0) {
    Write-Output "$prefix RESULT fail ($($failures.Count) problem(s), $checked expected files)"
    exit 1
}

Write-Output "$prefix OK $($expected.Count) PNG + $($licenseFiles.Count) license files, sizes and names match data/ui/README.md"
