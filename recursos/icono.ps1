# Dibuja recursos\icono.ico: dos tierras (la isla arriba y el dock abajo) unidas por un istmo.
param([string]$Out = "$PSScriptRoot\icono.ico", [string]$Png = '')
Add-Type -AssemblyName System.Drawing
function New-Round([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
    $p = New-Object Drawing.Drawing2D.GraphicsPath; $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90); $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90); $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure(); $p
}
function New-Icon([int]$px) {
    # Se dibuja en grande y se reduce: los bordes quedan limpios a 16 px.
    $n = 1024; $b = New-Object Drawing.Bitmap $n, $n; $g = [Drawing.Graphics]::FromImage($b)
    $g.SmoothingMode = 'AntiAlias'; $g.ScaleTransform($n / 100, $n / 100)
    $all = New-Object Drawing.RectangleF 0, 0, 100, 100
    $sea = New-Object Drawing.Drawing2D.LinearGradientBrush $all, ([Drawing.Color]::FromArgb(255, 20, 184, 166)), ([Drawing.Color]::FromArgb(255, 49, 46, 129)), 55
    $g.FillPath($sea, (New-Round 3 3 94 94 24))
    $white = [Drawing.Brushes]::White
    $sand = New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(255, 255, 209, 102))
    $g.FillRectangle($sand, 44, 30, 12, 40)
    $g.FillPath($white, (New-Round 29 20 42 17 8.5))
    $g.FillPath($white, (New-Round 16 61 68 20 9))
    $g.Dispose()
    $o = New-Object Drawing.Bitmap $px, $px; $g = [Drawing.Graphics]::FromImage($o)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'
    # En dos pasos, para que la reduccion promedie todos los puntos.
    $mid = New-Object Drawing.Bitmap ($px * 4), ($px * 4); $m = [Drawing.Graphics]::FromImage($mid)
    $m.InterpolationMode = 'HighQualityBicubic'; $m.PixelOffsetMode = 'HighQuality'; $m.DrawImage($b, 0, 0, $px * 4, $px * 4); $m.Dispose()
    $g.DrawImage($mid, 0, 0, $px, $px); $g.Dispose(); $b.Dispose(); $mid.Dispose(); $o
}
$images = foreach ($px in 16, 20, 24, 32, 40, 48, 64, 256) {
    $i = New-Icon $px; $ms = New-Object IO.MemoryStream
    if ($px -eq 256) { $i.Save($ms, [Drawing.Imaging.ImageFormat]::Png); if ($Png) { $i.Save($Png) } }
    else {
        $w = New-Object IO.BinaryWriter $ms
        $w.Write([int]40); $w.Write([int]$px); $w.Write([int](2 * $px)); $w.Write([int16]1); $w.Write([int16]32)
        foreach ($z in 1..6) { $w.Write([int]0) }
        for ($y = $px - 1; $y -ge 0; $y--) { for ($x = 0; $x -lt $px; $x++) { $w.Write($i.GetPixel($x, $y).ToArgb()) } }
        $w.Write((New-Object byte[] ([int][math]::Ceiling($px / 32) * 4 * $px))); $w.Flush()
    }
    , @($px, $ms.ToArray())
}
$f = New-Object IO.MemoryStream; $w = New-Object IO.BinaryWriter $f
$w.Write([int16]0); $w.Write([int16]1); $w.Write([int16]$images.Count); $at = 6 + 16 * $images.Count
foreach ($i in $images) {
    $w.Write([byte]($i[0] % 256)); $w.Write([byte]($i[0] % 256)); $w.Write([int16]0); $w.Write([int16]1); $w.Write([int16]32)
    $w.Write([int]$i[1].Length); $w.Write([int]$at); $at += $i[1].Length
}
foreach ($i in $images) { $w.Write([byte[]]$i[1]) }
[IO.File]::WriteAllBytes($Out, $f.ToArray()); "$Out $($f.Length) bytes"
