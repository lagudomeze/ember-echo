<#
.SYNOPSIS
Validate the PixelForge visual assets against 美术规格 v2.

.DESCRIPTION
Checks the machine-readable spec in data/visuals/manifest.json, the shared palette,
and every registered PNG:

  1. spec block has the values 美术规格 v2 requires (ortho / ortho34 / 64x64 / 2x ...);
  2. de-background model is u2net/BiRefNet/isnet and never RMBG (CC BY-NC);
  3. every asset entry has the required fields, a matching view_mode and an existing file;
  4. each PNG is a real PNG whose pixel size equals the declared pixel_size;
  5. status = "spec_v2" assets additionally must be 64x64 (tiles 32x32), fully
     transparent at the corners, use at most 32 colors from shared32, carry the
     1px outline color, and units must stand 40-48 art pixels tall.

Only 8-bit non-interlaced PNGs are decoded; anything else fails with a clear message.
No image library is required: IDAT is inflated with System.IO.Compression.ZLibStream.

.EXAMPLE
pwsh -File tools/check_visual_assets.ps1
#>
[CmdletBinding()]
param(
    [string]$Root = (Join-Path $PSScriptRoot '..\data\visuals')
)

$ErrorActionPreference = 'Stop'

# --- 规格 v2 的硬数值（与 docs/design/美术规格-v2.md §1 一一对应） -------------
$spec = @{
    Projection          = 'ortho'
    ViewMode            = 'ortho34'
    Canvas              = '64x64'
    TileArtPx           = 32
    WorldTile           = 64
    ArtScale            = 2
    PixelTargetH        = 46
    PixelTargetHRange   = @(40, 48)
    Palette             = 'shared32'
    PaletteMaxColors    = 32
    OutlinePx           = 1
    OutlineColor        = '#14100E'
    LightDirection      = 'upper-left'
    DeBackgroundAllowed = @('u2net', 'birefnet', 'isnet')
    AiGenerated         = $true
}

$failures = New-Object System.Collections.Generic.List[string]
$prefix = '[visual-assets]'

function Add-Failure([string]$Message) {
    $script:failures.Add($Message) | Out-Null
    Write-Output "$prefix FAIL $Message"
}

function Get-BeUInt32([byte[]]$Bytes, [int]$Offset) {
    return ([uint32]$Bytes[$Offset] -shl 24) -bor
        ([uint32]$Bytes[$Offset + 1] -shl 16) -bor
        ([uint32]$Bytes[$Offset + 2] -shl 8) -bor
        [uint32]$Bytes[$Offset + 3]
}

function Get-Paeth([int]$A, [int]$B, [int]$C) {
    $p = $A + $B - $C
    $pa = [math]::Abs($p - $A)
    $pb = [math]::Abs($p - $B)
    $pc = [math]::Abs($p - $C)
    if ($pa -le $pb -and $pa -le $pc) { return $A }
    if ($pb -le $pc) { return $B }
    return $C
}

function Read-Png([string]$Path) {
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 24) { return $null }
    $signature = @(0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
    for ($i = 0; $i -lt 8; $i++) {
        if ($bytes[$i] -ne $signature[$i]) { return $null }
    }

    $width = 0; $height = 0; $bitDepth = 0; $colorType = 0; $interlace = 0
    $plte = $null
    $idat = New-Object System.IO.MemoryStream
    $pos = 8
    while ($pos + 8 -le $bytes.Length) {
        $length = [int](Get-BeUInt32 $bytes $pos)
        $type = [System.Text.Encoding]::ASCII.GetString($bytes, $pos + 4, 4)
        $dataStart = $pos + 8
        switch ($type) {
            'IHDR' {
                $width = [int](Get-BeUInt32 $bytes $dataStart)
                $height = [int](Get-BeUInt32 $bytes ($dataStart + 4))
                $bitDepth = [int]$bytes[$dataStart + 8]
                $colorType = [int]$bytes[$dataStart + 9]
                $interlace = [int]$bytes[$dataStart + 12]
            }
            'PLTE' {
                $plte = New-Object byte[] $length
                [Array]::Copy($bytes, $dataStart, $plte, 0, $length)
            }
            'IDAT' {
                $idat.Write($bytes, $dataStart, $length)
            }
            'IEND' { $pos = $bytes.Length }
        }
        $pos = $dataStart + $length + 4
    }

    $bppByType = @{ 0 = 1; 2 = 3; 3 = 1; 4 = 2; 6 = 4 }
    $result = [pscustomobject]@{
        Width = $width; Height = $height; BitDepth = $bitDepth
        ColorType = $colorType; Rgba = $null
    }
    if ($bitDepth -ne 8 -or $interlace -ne 0 -or -not $bppByType.ContainsKey($colorType)) {
        return $result   # 只解 8-bit 非隔行；尺寸仍然可校验
    }

    $idat.Position = 0
    $inflate = New-Object System.IO.Compression.ZLibStream($idat, [System.IO.Compression.CompressionMode]::Decompress)
    $rawStream = New-Object System.IO.MemoryStream
    $inflate.CopyTo($rawStream)
    $inflate.Dispose()
    $raw = $rawStream.ToArray()

    $bpp = $bppByType[$colorType]
    $stride = $width * $bpp
    $expected = ($stride + 1) * $height
    if ($raw.Length -lt $expected) {
        Add-Failure "PNG 数据不完整: $Path"
        return $result
    }

    $pixels = New-Object byte[] ($stride * $height)
    $prev = New-Object byte[] $stride
    for ($y = 0; $y -lt $height; $y++) {
        $rowStart = $y * ($stride + 1)
        $filter = $raw[$rowStart]
        $base = $y * $stride
        for ($x = 0; $x -lt $stride; $x++) {
            $value = [int]$raw[$rowStart + 1 + $x]
            $a = if ($x -ge $bpp) { [int]$pixels[$base + $x - $bpp] } else { 0 }
            $b = [int]$prev[$x]
            $c = if ($x -ge $bpp) { [int]$prev[$x - $bpp] } else { 0 }
            switch ($filter) {
                0 { }
                1 { $value += $a }
                2 { $value += $b }
                3 { $value += [math]::Floor(($a + $b) / 2) }
                4 { $value += Get-Paeth $a $b $c }
                default {
                    Add-Failure "未知 PNG 过滤器 ${filter}: $Path"
                    return $result
                }
            }
            $pixels[$base + $x] = [byte]($value -band 0xFF)
        }
        [Array]::Copy($pixels, $base, $prev, 0, $stride)
    }

    # 展开成 RGBA，方便做透明角 / 色板 / 站立高度检查。
    $rgba = New-Object byte[] ($width * $height * 4)
    for ($i = 0; $i -lt ($width * $height); $i++) {
        $o = $i * 4
        switch ($colorType) {
            6 {
                for ($k = 0; $k -lt 4; $k++) { $rgba[$o + $k] = $pixels[$i * 4 + $k] }
            }
            2 {
                for ($k = 0; $k -lt 3; $k++) { $rgba[$o + $k] = $pixels[$i * 3 + $k] }
                $rgba[$o + 3] = 255
            }
            3 {
                $index = [int]$pixels[$i] * 3
                $rgba[$o] = $plte[$index]
                $rgba[$o + 1] = $plte[$index + 1]
                $rgba[$o + 2] = $plte[$index + 2]
                $rgba[$o + 3] = 255
            }
            0 {
                $g = $pixels[$i]
                $rgba[$o] = $g; $rgba[$o + 1] = $g; $rgba[$o + 2] = $g; $rgba[$o + 3] = 255
            }
            4 {
                $g = $pixels[$i * 2]
                $rgba[$o] = $g; $rgba[$o + 1] = $g; $rgba[$o + 2] = $g
                $rgba[$o + 3] = $pixels[$i * 2 + 1]
            }
        }
    }
    $result.Rgba = $rgba
    return $result
}

function Get-OpaqueBounds($Png) {
    $w = $Png.Width; $h = $Png.Height; $rgba = $Png.Rgba
    $minX = $w; $minY = $h; $maxX = -1; $maxY = -1
    for ($y = 0; $y -lt $h; $y++) {
        for ($x = 0; $x -lt $w; $x++) {
            if ($rgba[($y * $w + $x) * 4 + 3] -eq 0) { continue }
            if ($x -lt $minX) { $minX = $x }
            if ($x -gt $maxX) { $maxX = $x }
            if ($y -lt $minY) { $minY = $y }
            if ($y -gt $maxY) { $maxY = $y }
        }
    }
    if ($maxX -lt 0) { return $null }
    return [pscustomobject]@{
        MinX = $minX; MinY = $minY; MaxX = $maxX; MaxY = $maxY
        Width = $maxX - $minX + 1; Height = $maxY - $minY + 1
    }
}

function Get-PixelHex($Png, [int]$X, [int]$Y) {
    $o = ($Y * $Png.Width + $X) * 4
    return ('#{0:X2}{1:X2}{2:X2}' -f $Png.Rgba[$o], $Png.Rgba[$o + 1], $Png.Rgba[$o + 2]).ToUpperInvariant()
}

function Test-CornerAlpha($Png) {
    $w = $Png.Width; $h = $Png.Height
    $corners = @(@(0, 0), @(($w - 1), 0), @(0, ($h - 1)), @(($w - 1), ($h - 1)))
    foreach ($corner in $corners) {
        $o = ($corner[1] * $w + $corner[0]) * 4
        if ($Png.Rgba[$o + 3] -ne 0) {
            return "角点 ($($corner[0]),$($corner[1])) alpha=$($Png.Rgba[$o + 3])"
        }
    }
    return $null
}

# ---------------------------------------------------------------------------
# 1. manifest
# ---------------------------------------------------------------------------
$manifestPath = Join-Path $Root 'manifest.json'
if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
    Add-Failure "manifest 不存在: $manifestPath"
    Write-Output "$prefix RESULT fail (0 checks)"
    exit 1
}
$manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
if ($manifest.version -ne 2) {
    Add-Failure "manifest.version 应为 2（实际 $($manifest.version)）"
}
$ms = $manifest.spec
foreach ($pair in @(
        @('projection', $spec.Projection),
        @('view_mode', $spec.ViewMode),
        @('canvas', $spec.Canvas),
        @('tile_art_px', $spec.TileArtPx),
        @('world_tile', $spec.WorldTile),
        @('art_pixels_per_world_pixel', $spec.ArtScale),
        @('pixel_target_h', $spec.PixelTargetH),
        @('palette', $spec.Palette),
        @('palette_max_colors', $spec.PaletteMaxColors),
        @('outline_px', $spec.OutlinePx),
        @('outline_color', $spec.OutlineColor),
        @('light_direction', $spec.LightDirection),
        @('ai_generated', $spec.AiGenerated)
    )) {
    if ($ms.($pair[0]) -ne $pair[1]) {
        Add-Failure "spec.$($pair[0]) 应为 $($pair[1])（实际 $($ms.($pair[0])))"
    }
}
if ($ms.pixel_target_h_range[0] -ne $spec.PixelTargetHRange[0] -or
    $ms.pixel_target_h_range[1] -ne $spec.PixelTargetHRange[1]) {
    Add-Failure "spec.pixel_target_h_range 应为 40..48"
}
$model = "$($ms.debackground_model)".ToLowerInvariant()
if ($model -notin $spec.DeBackgroundAllowed) {
    Add-Failure "spec.debackground_model 不允许: $($ms.debackground_model)（应为 u2net/BiRefNet/isnet）"
}
if ($model -match 'rmbg') {
    Add-Failure "spec.debackground_model 仍是 RMBG（CC BY-NC，禁止）"
}
foreach ($required in @('license', 'debackground_license', 'generator', 'steam_disclosure', 'palette_file')) {
    if ([string]::IsNullOrWhiteSpace("$($ms.$required)")) {
        Add-Failure "spec.$required 缺失"
    }
}

# 2. 共享色板
$palettePath = Join-Path $Root ($ms.palette_file -replace '/', [System.IO.Path]::DirectorySeparatorChar)
$paletteSet = New-Object 'System.Collections.Generic.HashSet[string]'
if (-not (Test-Path -LiteralPath $palettePath -PathType Leaf)) {
    Add-Failure "色板文件不存在: $($ms.palette_file)"
} else {
    $palette = Get-Content -LiteralPath $palettePath -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($palette.name -ne $ms.palette) {
        Add-Failure "色板 name 应为 $($ms.palette)（实际 $($palette.name)）"
    }
    foreach ($color in $palette.colors) {
        if ($color -notmatch '^#[0-9A-Fa-f]{6}$') {
            Add-Failure "色板颜色格式不对: $color"
        } elseif (-not $paletteSet.Add($color.ToUpperInvariant())) {
            Add-Failure "色板颜色重复: $color"
        }
    }
    if ($paletteSet.Count -gt $spec.PaletteMaxColors) {
        Add-Failure "色板超过 $($spec.PaletteMaxColors) 色（实际 $($paletteSet.Count)）"
    }
    if ($paletteSet.Count -ne $spec.PaletteMaxColors) {
        Add-Failure "色板应为 $($spec.PaletteMaxColors) 色（实际 $($paletteSet.Count)）"
    }
}

# 3. 每个资产
$names = New-Object 'System.Collections.Generic.HashSet[string]'
$files = New-Object 'System.Collections.Generic.HashSet[string]'
$checked = 0
foreach ($asset in $manifest.assets) {
    $checked++
    foreach ($field in @('name', 'file', 'category', 'status', 'view_mode', 'seed', 'pixel_size')) {
        if ([string]::IsNullOrWhiteSpace("$($asset.$field)")) {
            Add-Failure "资产缺少字段 $field（$($asset.name)）"
        }
    }
    if (-not $names.Add("$($asset.name)")) { Add-Failure "资产 name 重复: $($asset.name)" }
    if (-not $files.Add("$($asset.file)")) { Add-Failure "资产 file 重复: $($asset.file)" }

    $expectedView = if ($asset.category -eq 'ui') { 'front' } else { $spec.ViewMode }
    if ($asset.view_mode -ne $expectedView) {
        Add-Failure "$($asset.name): view_mode 应为 $expectedView（实际 $($asset.view_mode)）"
    }
    if ($asset.status -notin @('legacy', 'spec_v2')) {
        Add-Failure "$($asset.name): status 应为 legacy / spec_v2（实际 $($asset.status)）"
    }

    $path = Join-Path $Root ($asset.file -replace '/', [System.IO.Path]::DirectorySeparatorChar)
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        Add-Failure "缺文件: $($asset.file)"
        continue
    }
    $png = Read-Png $path
    if ($null -eq $png) {
        Add-Failure "不是 PNG: $($asset.file)"
        continue
    }
    if ($png.BitDepth -ne 8) {
        Add-Failure "$($asset.file): 只支持 8-bit PNG（实际 $($png.BitDepth)）"
    }
    if ($asset.pixel_size -notmatch '^(\d+)x(\d+)$') {
        Add-Failure "$($asset.name): pixel_size 格式应为 WxH（实际 $($asset.pixel_size)）"
    } else {
        $declaredW = [int]$Matches[1]; $declaredH = [int]$Matches[2]
        if ($png.Width -ne $declaredW -or $png.Height -ne $declaredH) {
            Add-Failure "$($asset.file): 声明 $($asset.pixel_size)，实际 $($png.Width)x$($png.Height)"
        }
    }

    if ($asset.status -ne 'spec_v2') { continue }

    # 以下只约束新规格素材。
    $expectedCanvas = if ($asset.category -eq 'tile') { "$($spec.TileArtPx)x$($spec.TileArtPx)" } else { $spec.Canvas }
    $actualCanvas = "$($png.Width)x$($png.Height)"
    if ($actualCanvas -ne $expectedCanvas) {
        Add-Failure "$($asset.name): spec_v2 画布应为 $expectedCanvas（实际 $actualCanvas）"
    }
    if ($null -eq $png.Rgba) {
        Add-Failure "$($asset.name): 无法解码像素（需要 8-bit 非隔行）"
        continue
    }
    # 透明角约束的是单位/道具/图标这类贴片；图块是无缝整幅面，四角必须不透明。
    if ($asset.category -ne 'tile') {
        $corner = Test-CornerAlpha $png
        if ($null -ne $corner) {
            Add-Failure "$($asset.name): 背景不透明（$corner）"
        }
    }
    $bounds = Get-OpaqueBounds $png
    if ($null -eq $bounds) {
        Add-Failure "$($asset.name): 整张图全透明"
        continue
    }
    if ($asset.category -eq 'role') {
        if ($bounds.Height -lt $spec.PixelTargetHRange[0] -or $bounds.Height -gt $spec.PixelTargetHRange[1]) {
            Add-Failure "$($asset.name): 站立高度 $($bounds.Height) 不在 40..48 美术像素"
        }
    }

    $used = New-Object 'System.Collections.Generic.HashSet[string]'
    $outlineHits = 0
    for ($y = 0; $y -lt $png.Height; $y++) {
        for ($x = 0; $x -lt $png.Width; $x++) {
            $o = ($y * $png.Width + $x) * 4
            if ($png.Rgba[$o + 3] -eq 0) { continue }
            $hex = Get-PixelHex $png $x $y
            $used.Add($hex) | Out-Null
            if ($hex -eq $spec.OutlineColor.ToUpperInvariant()) { $outlineHits++ }
        }
    }
    # 描边色独立于 shared32：不占 32 色额度，也不要求出现在色板文件里。
    $outlineHex = $spec.OutlineColor.ToUpperInvariant()
    $paletteUsed = $used.Count
    if ($used.Contains($outlineHex)) { $paletteUsed-- }
    if ($paletteUsed -gt $spec.PaletteMaxColors) {
        Add-Failure "$($asset.name): 用了 $paletteUsed 色，超过 $($spec.PaletteMaxColors)"
    }
    foreach ($hex in $used) {
        if ($hex -eq $outlineHex) { continue }
        if (-not $paletteSet.Contains($hex)) {
            Add-Failure "$($asset.name): 颜色 $hex 不在 shared32 色板内"
        }
    }
    # 图块是无缝面，不描外轮廓；单位/道具/图标必须有 1px 深色描边。
    if ($asset.category -ne 'tile' -and $outlineHits -eq 0) {
        Add-Failure "$($asset.name): 找不到 1px 描边色 $($spec.OutlineColor)"
    }
}

if ($failures.Count -gt 0) {
    Write-Output "$prefix RESULT fail ($($failures.Count) problem(s), $checked assets)"
    exit 1
}
Write-Output "$prefix OK $checked assets, spec ortho/64x64/2x, palette $($paletteSet.Count) colors, debackground $($ms.debackground_model)"
