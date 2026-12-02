[CmdletBinding()]
param([Parameter(Mandatory)][string]$Package)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

function New-IconFrames([Drawing.Bitmap]$Artwork) {
    foreach ($size in 16, 24, 32, 48, 64, 256) {
        $frame = [Drawing.Bitmap]::new($size, $size, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $graphics = [Drawing.Graphics]::FromImage($frame)
        $png = [IO.MemoryStream]::new()
        try {
            $graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $graphics.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
            $graphics.DrawImage($Artwork, 0, 0, $size, $size)
            $frame.Save($png, [Drawing.Imaging.ImageFormat]::Png)
            [pscustomobject]@{ Size = $size; Data = $png.ToArray() }
        } finally {
            $png.Dispose()
            $graphics.Dispose()
            $frame.Dispose()
        }
    }
}

function Write-IconFile([string]$Path, [object[]]$Frames) {
    $writer = [IO.BinaryWriter]::new([IO.File]::Create($Path))
    try {
        $writer.Write([uint16]0)
        $writer.Write([uint16]1)
        $writer.Write([uint16]$Frames.Count)
        $offset = 6 + 16 * $Frames.Count
        foreach ($frame in $Frames) {
            # An ICO directory encodes 256 pixels as zero.
            $dimension = [byte]($frame.Size % 256)
            $writer.Write($dimension)
            $writer.Write($dimension)
            $writer.Write([uint16]0)
            $writer.Write([uint16]1)
            $writer.Write([uint16]32)
            $writer.Write([uint32]$frame.Data.Length)
            $writer.Write([uint32]$offset)
            $offset += $frame.Data.Length
        }
        foreach ($frame in $Frames) { $writer.Write([byte[]]$frame.Data) }
    } finally {
        $writer.Dispose()
    }
}

$packagePath = (Resolve-Path -LiteralPath $Package).ProviderPath
New-Item -ItemType Directory -Path (Join-Path $packagePath 'icons') -Force | Out-Null
$formats = & (Join-Path $PSScriptRoot 'Menu-Explorer.ps1') -Action ArchiveFormats
$rarArtwork = [IO.File]::ReadAllBytes((Join-Path $packagePath 'mithrilzip-rar.ico'))
$frameCount = [BitConverter]::ToUInt16($rarArtwork, 4)
$entry = 0..($frameCount - 1) | ForEach-Object { 6 + 16 * $_ } | Where-Object {
    $rarArtwork[$_] -eq 0 -and $rarArtwork[$_ + 1] -eq 0
} | Select-Object -First 1
if ($null -eq $entry) { throw 'The RAR icon needs a 256-pixel template.' }
$templateBytes = [IO.MemoryStream]::new($rarArtwork, [BitConverter]::ToInt32($rarArtwork, $entry + 12), [BitConverter]::ToInt32($rarArtwork, $entry + 8))
$template = [Drawing.Bitmap]::new($templateBytes)
$background = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(14, 36, 29))
$foreground = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(218, 250, 235))
$alignment = [Drawing.StringFormat]::new()
$alignment.Alignment = [Drawing.StringAlignment]::Center
$alignment.LineAlignment = [Drawing.StringAlignment]::Center
$badge = [Drawing.RectangleF]::new(32, 149, 192, 73)
try {
    foreach ($format in $formats | Where-Object { $_.Id -ne 'Rar' }) {
        $artwork = [Drawing.Bitmap]::new($template)
        $graphics = [Drawing.Graphics]::FromImage($artwork)
        $font = [Drawing.Font]::new('Segoe UI', 58, [Drawing.FontStyle]::Bold, [Drawing.GraphicsUnit]::Pixel)
        try {
            $graphics.TextRenderingHint = [Drawing.Text.TextRenderingHint]::AntiAliasGridFit
            $graphics.FillRectangle($background, $badge)
            $graphics.DrawString($format.Label, $font, $foreground, $badge, $alignment)
        } finally {
            $font.Dispose()
            $graphics.Dispose()
        }
        try {
            Write-IconFile (Join-Path $packagePath $format.Icon) @(New-IconFrames $artwork)
        } finally {
            $artwork.Dispose()
        }
    }
} finally {
    $template.Dispose()
    $templateBytes.Dispose()
    $background.Dispose()
    $foreground.Dispose()
    $alignment.Dispose()
}
