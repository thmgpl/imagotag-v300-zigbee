# Makes bitmap fonts from DejaVu Sans (free Bitstream Vera / DejaVu licence):
#  - tag-core/src/splash_font.rs   (start screen of the tag, 12x20)
#  - zigbee2mqtt/imagotag.mjs      (last line: text drawn by the converter)
# Only needed if you want other fonts, the generated files are already in the repo.
param([string]$FontDir = "$env:WINDIR\Fonts")
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName PresentationCore
Add-Type -ReferencedAssemblies System.Drawing @'
using System;
using System.Drawing;
using System.Drawing.Text;
public static class GlyphTool {
    // Draws one character without smoothing, returns rows of bits, MSB first.
    public static byte[] Render(Font font, string text, int width, int height, float x, float y) {
        int stride = (width + 7) / 8;
        byte[] result = new byte[stride * height];
        using (var bitmap = new Bitmap(width, height))
        using (var g = Graphics.FromImage(bitmap)) {
            g.Clear(Color.White);
            g.TextRenderingHint = TextRenderingHint.SingleBitPerPixelGridFit;
            using (var format = new StringFormat(StringFormat.GenericTypographic)) {
                format.FormatFlags |= StringFormatFlags.MeasureTrailingSpaces | StringFormatFlags.NoClip;
                g.DrawString(text, font, Brushes.Black, x, y, format);
            }
            for (int row = 0; row < height; row++)
                for (int col = 0; col < width; col++)
                    if (bitmap.GetPixel(col, row).R < 128)
                        result[row * stride + col / 8] |= (byte)(0x80 >> (col % 8));
        }
        return result;
    }
}
'@
$root = Split-Path -Parent $PSScriptRoot
$fonts = New-Object System.Drawing.Text.PrivateFontCollection

function Get-Font([string]$File, [float]$Pixels) {
    $script:fonts = New-Object System.Drawing.Text.PrivateFontCollection
    $script:fonts.AddFontFile((Join-Path $FontDir $File))
    $family = $script:fonts.Families[0]
    foreach ($style in 'Regular', 'Bold') {
        if ($family.IsStyleAvailable($style)) {
            return New-Object System.Drawing.Font($family, $Pixels, [System.Drawing.FontStyle]$style, [System.Drawing.GraphicsUnit]::Pixel)
        }
    }
}

# --- start screen ---
$font = Get-Font 'DejaVuSansMono-Bold.ttf' 19
$chars = " 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ?"
$out = New-Object System.Text.StringBuilder
[void]$out.AppendLine("//! Wygenerowane przez tools/generate_splash_font.ps1 z DejaVu Sans Mono Bold.`n")
[void]$out.AppendLine("pub const GLYPH_WIDTH: usize = 12;`npub const GLYPH_HEIGHT: usize = 20;`n")
[void]$out.AppendLine("/// Spacja, 0-9, A-Z, ?. Bit 11 to lewa kolumna.")
[void]$out.AppendLine("pub static GLYPHS: [[u16; GLYPH_HEIGHT]; $($chars.Length)] = [")
foreach ($c in $chars.ToCharArray()) {
    $bits = [GlyphTool]::Render($font, [string]$c, 12, 20, 0, -1)
    $rows = for ($r = 0; $r -lt 20; $r++) { '0x{0:X3}' -f ((([int]$bits[$r * 2]) -shl 4) -bor ([int]$bits[$r * 2 + 1] -shr 4)) }
    [void]$out.AppendLine("    [$($rows -join ', ')], // $c")
}
[void]$out.AppendLine("];")
[IO.File]::WriteAllText((Join-Path $root 'tag-core\src\splash_font.rs'), $out.ToString().Replace("`r`n", "`n"))

# --- converter text ---
$polish = -join (0x104, 0x106, 0x118, 0x141, 0x143, 0xD3, 0x15A, 0x179, 0x17B, 0x105, 0x107, 0x119, 0x142, 0x144, 0xF3, 0x15B, 0x17A, 0x17C | ForEach-Object { [char]$_ })
$extra = -join (0xB0, 0xB2, 0xB3, 0xB5, 0xB7, 0xD7, 0x2013, 0x2026, 0x20AC, 0x2190, 0x2191, 0x2192, 0x2193, 0x2022, 0xFFFD | ForEach-Object { [char]$_ })
$chars = (-join (32..126 | ForEach-Object { [char]$_ })) + $polish + $extra
$file = 'DejaVuSansCondensed-Bold.ttf'
$face = New-Object System.Windows.Media.GlyphTypeface([Uri](Join-Path $FontDir $file))
$sizes = foreach ($pixels in 24, 36, 56, 88) {
    $font = Get-Font $file $pixels
    $height = [int][Math]::Ceiling($pixels * 1.2)
    $advance = New-Object System.Collections.Generic.List[int]
    $stream = New-Object IO.MemoryStream
    foreach ($c in $chars.ToCharArray()) {
        $a = [int][Math]::Round($face.AdvanceWidths[$face.CharacterToGlyphMap[[int]$c]] * $pixels)
        $advance.Add($a)
        $bits = [GlyphTool]::Render($font, [string]$c, $a, $height, 0, 0)
        $stream.Write($bits, 0, $bits.Length)
    }
    $packed = New-Object IO.MemoryStream
    $deflate = New-Object IO.Compression.DeflateStream($packed, [IO.Compression.CompressionLevel]::Optimal, $true)
    $raw = $stream.ToArray(); $deflate.Write($raw, 0, $raw.Length); $deflate.Dispose()
    [pscustomobject]@{ height = $height; advance = $advance.ToArray(); data = [Convert]::ToBase64String($packed.ToArray()) }
}
$json = [pscustomobject]@{ chars = $chars; sizes = $sizes } | ConvertTo-Json -Depth 5 -Compress
$converter = Join-Path $root 'zigbee2mqtt\imagotag.mjs'
$lines = [IO.File]::ReadAllLines($converter) | ForEach-Object { if ($_.StartsWith('const FONT = ')) { "const FONT = $json;" } else { $_ } }
[IO.File]::WriteAllText($converter, ($lines -join "`n") + "`n")
"splash_font.rs and imagotag.mjs written"
