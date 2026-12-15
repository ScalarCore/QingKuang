# Assemble a synthetic recording walkthrough using the native toolbar test render.
param([Parameter(Mandatory)][string]$Toolbar)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing,PresentationCore
$bar=[Drawing.Bitmap]::new($Toolbar)
$gif=[Windows.Media.Imaging.GifBitmapEncoder]::new()
function New-Brush([string]$hex){[Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml($hex))}
function Write-DemoLabel($text,$x,$y,$px,$color){
    $font=[Drawing.Font]::new('Segoe UI',$px,[Drawing.FontStyle]::Bold,[Drawing.GraphicsUnit]::Pixel)
    $brush=New-Brush $color
    $g.DrawString($text,$font,$brush,$x,$y)
    $font.Dispose()
    $brush.Dispose()
}
$bg=New-Brush '#edf3fc'
$blue=New-Brush '#3774ea'
$muted=New-Brush '#bed4fa'
$pen=[Drawing.Pen]::new([Drawing.ColorTranslator]::FromHtml('#f53f3f'),4)
for($i=0;$i -le 20;$i++){
    $bmp=[Drawing.Bitmap]::new(840,392)
    $g=[Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode='AntiAlias'
    $g.TextRenderingHint='AntiAliasGridFit'
    $g.FillRectangle($bg,0,0,840,392)
    $g.FillRectangle([Drawing.Brushes]::White,36,28,768,246)
    Write-DemoLabel 'QINGKUANG   /   REC' 66 66 16 '#376cda'
    Write-DemoLabel 'Weekly report' 64 101 34 '#142649'
    Write-DemoLabel '+ 28.4%' 65 167 40 '#166b57'
    $values=@(64,91,73,106,99,130,159)
    for($j=0;$j -lt 7;$j++){
        $h=$values[$j]
        $brush=if($j -eq 6){$blue}else{$muted}
        $g.FillRectangle($brush,(355+59*$j),(224-$h),36,$h)
    }
    $frac=[Math]::Min(1.0,$i/13.0)
    $x=686+86*$frac
    $y=48+192*$frac
    if($i -gt 0){$g.DrawRectangle($pen,686,48,[int]($x-686),[int]($y-48))}
    $pts=[Drawing.PointF[]]@([Drawing.PointF]::new($x,$y),[Drawing.PointF]::new(($x+6),($y+20)),[Drawing.PointF]::new(($x+11),($y+12)),[Drawing.PointF]::new(($x+21),($y+9)))
    $g.FillPolygon([Drawing.Brushes]::Black,$pts)
    $g.DrawPolygon([Drawing.Pens]::White,$pts)
    $g.DrawImage($bar,[Drawing.Rectangle]::new(167,302,506,60),0,0,$bar.Width,[int]($bar.Width*40/337),[Drawing.GraphicsUnit]::Pixel)
    $g.FillRectangle([Drawing.Brushes]::White,176,307,75,48)
    Write-DemoLabel ('00:0'+[Math]::Floor($i/6)) 183 318 20 '#142649'
    $g.Dispose()
    $stream=[IO.MemoryStream]::new()
    $bmp.Save($stream,[Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    $stream.Position=0
    $frame=[Windows.Media.Imaging.BitmapFrame]::Create($stream,[Windows.Media.Imaging.BitmapCreateOptions]::None,[Windows.Media.Imaging.BitmapCacheOption]::OnLoad)
    $gif.Frames.Add($frame)
    $stream.Dispose()
}
$bar.Dispose()
# WIC discards GIF timing metadata when converting from PNG. Supply the
# animation extension and delays after encoding the full-size frames.
$memory=[IO.MemoryStream]::new()
$gif.Save($memory)
$data=$memory.ToArray()
$memory.Dispose()
$indices=[regex]::Matches([Text.Encoding]::Latin1.GetString($data),'\x21\xF9\x04')
if($indices.Count -ne 21 -or $indices[0].Index -ne 13){throw 'Unexpected GIF encoder layout'}
for($i=0;$i -lt $indices.Count;$i++){
    $data[$indices[$i].Index+4]=if($i -eq 20){135}else{16}
}
$loop=[byte[]](33,255,11)+[Text.Encoding]::ASCII.GetBytes('NETSCAPE2.0')+[byte[]](3,1,0,0,0)
$dest=[IO.File]::Create((Join-Path $PSScriptRoot '..\docs\demo.gif'))
try{
    $dest.Write($data,0,13)
    $dest.Write($loop,0,$loop.Length)
    $dest.Write($data,13,$data.Length-13)
}finally{$dest.Dispose()}
