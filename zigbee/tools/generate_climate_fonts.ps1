# Makes tag-core/src/climate_font.rs: fonts of the climate screen, which the tag draws itself.
# Barlow Semi Condensed Bold and IBM Plex Sans Condensed SemiBold (OFL licence, fonts folder).
# Only needed if you want other fonts, the generated file is already in the repo.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName PresentationCore
Add-Type -ReferencedAssemblies System.Drawing @'
using System;
using System.Drawing;
using System.Drawing.Text;
public static class ColumnGlyphs {
    // Character image with a `pad` margin on both sides, true = ink.
    public static bool[,] Render(Font font, string text, int width, int height, int pad) {
        var ink = new bool[width + 2 * pad, height];
        using (var bitmap = new Bitmap(width + 2 * pad, height))
        using (var g = Graphics.FromImage(bitmap)) {
            g.Clear(Color.White);
            g.TextRenderingHint = TextRenderingHint.SingleBitPerPixelGridFit;
            using (var format = new StringFormat(StringFormat.GenericTypographic)) {
                format.FormatFlags |= StringFormatFlags.MeasureTrailingSpaces | StringFormatFlags.NoClip;
                g.DrawString(text, font, Brushes.Black, pad, 0, format);
            }
            for (int x = 0; x < width + 2 * pad; x++)
                for (int y = 0; y < height; y++)
                    ink[x, y] = bitmap.GetPixel(x, y).R < 128;
        }
        return ink;
    }
}
'@
$root = Split-Path -Parent $PSScriptRoot
$dir = Join-Path $PSScriptRoot 'fonts'
$minus = [char]0x2212; $degree = [char]0xB0; $ellipsis = [char]0x2026
$polish = -join (0x104, 0x106, 0x118, 0x141, 0x143, 0xD3, 0x15A, 0x179, 0x17B, 0x105, 0x107, 0x119, 0x142, 0x144, 0xF3, 0x15B, 0x17A, 0x17C | ForEach-Object { [char]$_ })
$ascii = -join (32..126 | ForEach-Object { [char]$_ })
$sets = @(
    @{ name = 'HERO'; file = 'BarlowSemiCondensed-Bold.ttf'; size = 108; chars = "0123456789,$minus$degree"; doc = 'Stopnie na zewnatrz' },
    @{ name = 'TEMP'; file = 'BarlowSemiCondensed-Bold.ttf'; size = 64; chars = "0123456789,$minus$degree"; doc = 'Temperatury' },
    @{ name = 'NAME'; file = 'BarlowSemiCondensed-Bold.ttf'; size = 26; chars = "$ascii$polish$ellipsis"; doc = 'Nazwy' },
    @{ name = 'SMALL'; file = 'IBMPlexSansCondensed-SemiBold.ttf'; size = 21; chars = "0123456789,:% $minus$degree"; doc = 'Male liczby' },
    @{ name = 'TINY'; file = 'IBMPlexSansCondensed-SemiBold.ttf'; size = 17; chars = '0123456789'; doc = 'Godziny pod wykresami' },
    @{ name = 'SIGN'; file = 'IBMPlexSansCondensed-SemiBold.ttf'; size = 14; chars = 'thmg.pl'; doc = 'Podpis' }
)
$out = New-Object System.Text.StringBuilder
[void]$out.Append("//! Wygenerowane przez tools/generate_climate_fonts.ps1.`n//! Barlow Semi Condensed Bold i IBM Plex Sans Condensed SemiBold (OFL).`n`nuse crate::climate::Font;`n")
foreach ($set in $sets) {
    $fonts = New-Object System.Drawing.Text.PrivateFontCollection
    $fonts.AddFontFile((Join-Path $dir $set.file))
    $family = $fonts.Families[0]
    $style = 'Regular', 'Bold' | Where-Object { $family.IsStyleAvailable($_) } | Select-Object -First 1
    $font = New-Object System.Drawing.Font($family, $set.size, [System.Drawing.FontStyle]$style, [System.Drawing.GraphicsUnit]::Pixel)
    $face = New-Object System.Windows.Media.GlyphTypeface([Uri](Join-Path $dir $set.file))
    $height = [int]($set.size * 1.6)
    $baseline = [int][Math]::Round($family.GetCellAscent($style) * $set.size / $family.GetEmHeight($style))
    $chars = $set.chars.ToCharArray() | Sort-Object { [int]$_ } -Unique
    $pad = 8
    $top = $height; $bottom = 0; $lost = 0
    $glyphs = foreach ($c in $chars) {
        $width = [int][Math]::Round($face.AdvanceWidths[$face.CharacterToGlyphMap[[int]$c]] * $set.size)
        $ink = [ColumnGlyphs]::Render($font, [string]$c, $width, $height, $pad)
        for ($x = 0; $x -lt $width + 2 * $pad; $x++) { for ($y = 0; $y -lt $height; $y++) { if ($ink[$x, $y]) {
            if ($x -lt $pad -or $x -ge $width + $pad) { $lost++ } else { if ($y -lt $top) { $top = $y }; if ($y -gt $bottom) { $bottom = $y } }
        } } }
        [pscustomobject]@{ char = $c; width = $width; ink = $ink }
    }
    $rows = $bottom - $top + 1
    $stride = [int][Math]::Ceiling($rows / 8)
    $data = New-Object System.Collections.Generic.List[string]
    $starts = New-Object System.Collections.Generic.List[int]
    $columns = 0
    foreach ($glyph in $glyphs) {
        $starts.Add($columns); $columns += $glyph.width
        for ($x = 0; $x -lt $glyph.width; $x++) {
            for ($part = 0; $part -lt $stride; $part++) {
                $byte = 0
                for ($bit = 0; $bit -lt 8; $bit++) {
                    $y = $top + $part * 8 + $bit
                    if ($y -le $bottom -and $glyph.ink[($x + $pad), $y]) { $byte = $byte -bor (0x80 -shr $bit) }
                }
                $data.Add($byte.ToString())
            }
        }
    }
    $starts.Add($columns)
    $list = ($chars | ForEach-Object { "'\u{" + ([int]$_).ToString('x') + "}'" }) -join ', '
    [void]$out.Append("`n/// $($set.doc), $($set.size) px.`npub static $($set.name): Font = Font {`n    ascent: $($baseline - $top),`n    stride: $stride,`n    chars: &[$list],`n    starts: &[$($starts -join ', ')],`n    data: &[$($data -join ',')],`n};`n")
    "$($set.name): $($chars.Count) characters, height $rows, above baseline $($baseline - $top), $($data.Count) B, clipped pixels: $lost"
}
[IO.File]::WriteAllText((Join-Path $root 'tag-core\src\climate_font.rs'), $out.ToString())
