# Generate installer artwork from the application's existing icon using Windows APIs.
param([string] $Output = 'target/windows-installers/branding')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.Drawing
New-Item $Output -ItemType Directory -Force | Out-Null
$Output = (Resolve-Path $Output).Path
$icon = [System.Drawing.Icon]::new((Resolve-Path 'src-tauri/icons/icon.ico').Path, 256, 256)
$logo = $icon.ToBitmap()
function Save-Artwork([string] $Name, [int] $Width, [int] $Height, [scriptblock] $Draw) {
    $bitmap = [System.Drawing.Bitmap]::new($Width, $Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.SmoothingMode = 'AntiAlias'
        $graphics.InterpolationMode = 'HighQualityBicubic'
        & $Draw $graphics
        $bitmap.Save((Join-Path $Output $Name), [System.Drawing.Imaging.ImageFormat]::Png)
    } finally { $graphics.Dispose(); $bitmap.Dispose() }
}
try {
    Save-Artwork 'logo.png' 64 64 { param($g)
        $g.Clear([System.Drawing.Color]::Transparent)
        $g.DrawImage($logo, 0, 0, 64, 64)
    }
    Save-Artwork 'banner.png' 493 58 { param($g)
        $g.Clear([System.Drawing.Color]::White)
        $g.DrawImage($logo, 441, 7, 44, 44)
    }
    Save-Artwork 'dialog.png' 493 312 { param($g)
        $g.Clear([System.Drawing.Color]::White)
        $background = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(20,20,22))
        $foreground = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(241,239,245))
        $muted = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(194,179,245))
        $brand = [System.Drawing.Font]::new('Segoe UI', 17, [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Pixel)
        $small = [System.Drawing.Font]::new('Segoe UI', 12, [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Pixel)
        try {
            $g.FillRectangle($background, 0, 0, 165, 312)
            $g.DrawImage($logo, 42, 44, 80, 80)
            $g.DrawString('Elo Talks', $brand, $foreground, 44, 144)
            $g.DrawString("Your conversations.`nYour space.", $small, $muted, 25, 182)
        } finally { $background.Dispose(); $foreground.Dispose(); $muted.Dispose(); $brand.Dispose(); $small.Dispose() }
    }
} finally { $logo.Dispose(); $icon.Dispose() }
