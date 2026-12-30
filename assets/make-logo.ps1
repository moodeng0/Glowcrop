# Draws the Glowcrop logo and saves it as logo.png and logo.ico next to this script.
# Run it again after changing a color or shape below.
param([string[]]$Light = @('#FF6FCB', '#9A4DFF', '#3B5BFF'), [string]$Folder = $PSScriptRoot)
Add-Type -AssemblyName PresentationCore, PresentationFramework, WindowsBase, System.Xaml

# A glowing square (your screen) behind a piece of glass with the four corners of a selection.
# Everything is drawn on a 256 x 256 grid.
function New-LogoDrawing([double]$pixels) {
    $small = $pixels -le 32
    $edge = if ($pixels -le 20) { 26 } elseif ($small) { 21 } else { 15 }  # thicker corners so tiny sizes stay readable
    $haze = if ($small) { 0 } else { .7 }                                  # skip the outer glow at tiny sizes
    $rim = if ($small) { 0 } else { .38 }
    $l = 90; $h = 232; $r = 36                                             # where the corners are, and how round
    $e = if ($small) { 0 } else { 5 }                                      # how far they go on after the round part
    $a = $l + $r; $b = $h - $r
    $corners = "M $l,$($a+$e) L $l,$a A $r,$r 0 0 1 $a,$l L $($a+$e),$l " +
               "M $($b-$e),$l L $b,$l A $r,$r 0 0 1 $h,$a L $h,$($a+$e) " +
               "M $h,$($b-$e) L $h,$b A $r,$r 0 0 1 $b,$h L $($b-$e),$h " +
               "M $($a+$e),$h L $a,$h A $r,$r 0 0 1 $l,$b L $l,$($b-$e)"
    [xml]$x = @"
<Canvas xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" Width="256" Height="256" ClipToBounds="True">
  <Canvas.Resources>
    <LinearGradientBrush x:Key="Light" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" StartPoint="0,0" EndPoint="1,1">
      <GradientStop Color="$($Light[0])" Offset="0"/>
      <GradientStop Color="$($Light[1])" Offset=".5"/>
      <GradientStop Color="$($Light[2])" Offset="1"/>
    </LinearGradientBrush>
  </Canvas.Resources>

  <Rectangle Canvas.Left="28" Canvas.Top="28" Width="164" Height="164" RadiusX="49" RadiusY="49" Fill="{StaticResource Light}" Opacity="$haze">
    <Rectangle.Effect><BlurEffect Radius="44" RenderingBias="Quality"/></Rectangle.Effect>
  </Rectangle>
  <Rectangle Canvas.Left="28" Canvas.Top="28" Width="164" Height="164" RadiusX="49" RadiusY="49" Fill="{StaticResource Light}"/>

  <Canvas Width="256" Height="256">
    <Canvas.Clip><RectangleGeometry Rect="$l,$l,$($h-$l),$($h-$l)" RadiusX="$r" RadiusY="$r"/></Canvas.Clip>
    <Rectangle Width="256" Height="256" Fill="#FF211C2C"/>
    <Rectangle Canvas.Left="22" Canvas.Top="22" Width="176" Height="176" RadiusX="55" RadiusY="55" Fill="{StaticResource Light}">
      <Rectangle.Effect><BlurEffect Radius="44" RenderingBias="Quality"/></Rectangle.Effect>
    </Rectangle>
    <Rectangle Canvas.Left="$l" Canvas.Top="$l" Width="$($h-$l)" Height="$($h-$l)">
      <Rectangle.Fill>
        <LinearGradientBrush StartPoint=".25,0" EndPoint=".75,1">
          <GradientStop Color="#4DFFFFFF" Offset="0"/>
          <GradientStop Color="#1AFFFFFF" Offset="1"/>
        </LinearGradientBrush>
      </Rectangle.Fill>
    </Rectangle>
  </Canvas>
  <Rectangle Canvas.Left="$($l-1.5)" Canvas.Top="$($l-1.5)" Width="$($h-$l+3)" Height="$($h-$l+3)" RadiusX="$($r+1.5)" RadiusY="$($r+1.5)" Stroke="White" StrokeThickness="3" Opacity="$rim"/>
  <Path Data="$corners" Stroke="White" StrokeThickness="$edge" StrokeStartLineCap="Round" StrokeEndLineCap="Round"/>
</Canvas>
"@
    [Windows.Markup.XamlReader]::Load((New-Object System.Xml.XmlNodeReader $x))
}
function New-LogoBitmap([int]$pixels) {
    $box = New-Object Windows.Controls.Viewbox
    $box.Child = New-LogoDrawing $pixels
    $size = New-Object Windows.Size $pixels, $pixels
    $box.Measure($size); $box.Arrange((New-Object Windows.Rect $size)); $box.UpdateLayout()
    $bitmap = New-Object Windows.Media.Imaging.RenderTargetBitmap $pixels, $pixels, 96, 96, ([Windows.Media.PixelFormats]::Pbgra32)
    $bitmap.Render($box)
    $bitmap
}

function New-LogoPng([int]$pixels) {
    $encoder = New-Object Windows.Media.Imaging.PngBitmapEncoder
    $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create((New-LogoBitmap $pixels)))
    $memory = New-Object IO.MemoryStream
    $encoder.Save($memory)
    , $memory.ToArray()
}

# Icon sizes below 256 are stored as plain pixels, bottom row first, which every program can read.
function New-LogoIconImage([int]$pixels) {
    $flat = New-Object Windows.Media.Imaging.FormatConvertedBitmap (New-LogoBitmap $pixels), ([Windows.Media.PixelFormats]::Bgra32), $null, 0
    $stride = $pixels * 4
    $data = New-Object byte[] ($stride * $pixels)
    $flat.CopyPixels($data, $stride, 0)
    $maskSize = [int]([math]::Ceiling($pixels / 32) * 4 * $pixels)
    $memory = New-Object IO.MemoryStream
    $writer = New-Object IO.BinaryWriter $memory
    $writer.Write([int]40); $writer.Write([int]$pixels); $writer.Write([int]($pixels * 2))
    $writer.Write([uint16]1); $writer.Write([uint16]32); $writer.Write([int]0)
    $writer.Write([int]($data.Length + $maskSize))
    foreach ($unused in 1..4) { $writer.Write([int]0) }
    for ($row = $pixels - 1; $row -ge 0; $row--) { $writer.Write($data, $row * $stride, $stride) }
    $writer.Write((New-Object byte[] $maskSize))
    , $memory.ToArray()
}

[IO.File]::WriteAllBytes("$Folder\logo.png", (New-LogoPng 1024))

# An .ico file is a small list followed by one picture per size.
$sizes = 16, 20, 24, 32, 48, 64, 128, 256
$pictures = foreach ($s in $sizes) { if ($s -lt 256) { , (New-LogoIconImage $s) } else { , (New-LogoPng $s) } }
$out = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $side = [byte]($sizes[$i] % 256)
    $w.Write($side); $w.Write($side); $w.Write([uint16]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$pictures[$i].Length); $w.Write([uint32]$offset)
    $offset += $pictures[$i].Length
}
foreach ($p in $pictures) { $w.Write([byte[]]$p) }
[IO.File]::WriteAllBytes("$Folder\logo.ico", $out.ToArray())
"Saved logo.png and logo.ico"
