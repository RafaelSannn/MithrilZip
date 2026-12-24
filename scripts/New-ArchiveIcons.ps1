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

    # Generate MithrilZip-branded action icons for Explorer context menu items.
    $appArtworkBytes = [IO.File]::ReadAllBytes((Join-Path $packagePath 'mithrilzip.ico'))
    $appFrameCount = [BitConverter]::ToUInt16($appArtworkBytes, 4)
    $appEntry = 0..($appFrameCount - 1) | ForEach-Object { 6 + 16 * $_ } | Where-Object {
        $appArtworkBytes[$_] -eq 0 -and $appArtworkBytes[$_ + 1] -eq 0
    } | Select-Object -First 1
    if ($null -ne $appEntry) {
        $appStream = [IO.MemoryStream]::new($appArtworkBytes, [BitConverter]::ToInt32($appArtworkBytes, $appEntry + 12), [BitConverter]::ToInt32($appArtworkBytes, $appEntry + 8))
        $appBase = [Drawing.Bitmap]::new($appStream)
        $haloBrush = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(245, 7, 22, 17))
        $fgBrush = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(255, 244, 255, 250))
        $checkPen = [Drawing.Pen]::new([Drawing.Color]::FromArgb(255, 244, 255, 250), 18)
        $checkPen.StartCap = [Drawing.Drawing2D.LineCap]::Round
        $checkPen.EndCap = [Drawing.Drawing2D.LineCap]::Round
        $checkPen.LineJoin = [Drawing.Drawing2D.LineJoin]::Round
        $actionSpecs = @(
            @{ Kind = 'extract'; Color = [Drawing.Color]::FromArgb(255, 20, 154, 114) }
            @{ Kind = 'folder'; Color = [Drawing.Color]::FromArgb(255, 27, 126, 168) }
            @{ Kind = 'test'; Color = [Drawing.Color]::FromArgb(255, 31, 157, 85) }
            @{ Kind = 'hash'; Color = [Drawing.Color]::FromArgb(255, 59, 104, 168) }
            @{ Kind = 'compress'; Color = [Drawing.Color]::FromArgb(255, 14, 138, 106) }
        )
        try {
            foreach ($spec in $actionSpecs) {
                $iconBmp = [Drawing.Bitmap]::new(256, 256, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
                $g = [Drawing.Graphics]::FromImage($iconBmp)
                $fillBrush = [Drawing.SolidBrush]::new($spec.Color)
                try {
                    $g.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
                    $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                    $g.DrawImage($appBase, 0, 0, 256, 256)
                    $g.FillEllipse($haloBrush, 116, 116, 136, 136)
                    $g.FillEllipse($fillBrush, 126, 126, 116, 116)
                    switch ($spec.Kind) {
                        'extract' {
                            $pts = [Drawing.Point[]]@(
                                [Drawing.Point]::new(184, 142),
                                [Drawing.Point]::new(154, 174),
                                [Drawing.Point]::new(173, 174),
                                [Drawing.Point]::new(173, 206),
                                [Drawing.Point]::new(195, 206),
                                [Drawing.Point]::new(195, 174),
                                [Drawing.Point]::new(214, 174)
                            )
                            $g.FillPolygon($fgBrush, $pts)
                            $g.FillRectangle($fgBrush, 152, 212, 64, 14)
                        }
                        'folder' {
                            $g.FillRectangle($fgBrush, 148, 154, 36, 20)
                            $g.FillRectangle($fgBrush, 148, 164, 72, 52)
                        }
                        'test' {
                            $pts = [Drawing.Point[]]@(
                                [Drawing.Point]::new(152, 186),
                                [Drawing.Point]::new(175, 210),
                                [Drawing.Point]::new(218, 158)
                            )
                            $g.DrawLines($checkPen, $pts)
                        }
                        'hash' {
                            $g.FillRectangle($fgBrush, 164, 148, 14, 72)
                            $g.FillRectangle($fgBrush, 190, 148, 14, 72)
                            $g.FillRectangle($fgBrush, 148, 166, 72, 14)
                            $g.FillRectangle($fgBrush, 148, 190, 72, 14)
                        }
                        'compress' {
                            $g.FillRectangle($fgBrush, 174, 146, 20, 76)
                            $g.FillRectangle($fgBrush, 146, 174, 76, 20)
                        }
                    }
                } finally {
                    $fillBrush.Dispose()
                    $g.Dispose()
                }
                try {
                    Write-IconFile (Join-Path $packagePath "icons\action-$($spec.Kind).ico") @(New-IconFrames $iconBmp)
                } finally {
                    $iconBmp.Dispose()
                }
            }
        } finally {
            $checkPen.Dispose()
            $fgBrush.Dispose()
            $haloBrush.Dispose()
            $appBase.Dispose()
            $appStream.Dispose()
        }
    }
} finally {
    $template.Dispose()
    $templateBytes.Dispose()
    $background.Dispose()
    $foreground.Dispose()
    $alignment.Dispose()
}
