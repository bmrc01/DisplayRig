[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ReferencePng,
    [Parameter(Mandatory)][string]$CandidatePng,
    [Parameter(Mandatory)][int]$ReferenceLeft,
    [Parameter(Mandatory)][int]$ReferenceTop,
    [Parameter(Mandatory)][int]$CandidateLeft,
    [Parameter(Mandatory)][int]$CandidateTop,
    [Parameter(Mandatory)][ValidateRange(1,4096)][int]$Width,
    [Parameter(Mandatory)][ValidateRange(1,4096)][int]$Height,
    [ValidateRange(0,255)][int]$ChannelTolerance=0
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing.Common
$reference=[Drawing.Bitmap]::new((Resolve-Path -LiteralPath $ReferencePng).Path)
try {
    $candidate=[Drawing.Bitmap]::new((Resolve-Path -LiteralPath $CandidatePng).Path)
    try {
        foreach($region in @(@($ReferenceLeft,$ReferenceTop,$reference.Width,$reference.Height),@($CandidateLeft,$CandidateTop,$candidate.Width,$candidate.Height))){
            if($region[0] -lt 0 -or $region[1] -lt 0 -or $region[0]+$Width -gt $region[2] -or $region[1]+$Height -gt $region[3]){
                throw 'A comparison crop is outside its image.'
            }
        }
        [long]$changed=0
        [long]$sum=0
        [long]$count=0
        [int]$max=0
        $histogram=[long[]]::new(256)
        for($y=0;$y -lt $Height;$y++){
            for($x=0;$x -lt $Width;$x++){
                $a=$reference.GetPixel($ReferenceLeft+$x,$ReferenceTop+$y)
                $b=$candidate.GetPixel($CandidateLeft+$x,$CandidateTop+$y)
                $dr=[Math]::Abs([int]$a.R-[int]$b.R)
                $dg=[Math]::Abs([int]$a.G-[int]$b.G)
                $db=[Math]::Abs([int]$a.B-[int]$b.B)
                $sum+=$dr+$dg+$db
                $count+=3
                $pixelMax=[Math]::Max([Math]::Max($dr,$dg),$db)
                $histogram[$pixelMax]++
                if($pixelMax -gt $ChannelTolerance){$changed++}
                $max=[Math]::Max($max,$pixelMax)
            }
        }
        $p95Target=[Math]::Ceiling($Width*$Height*0.95)
        [long]$seen=0
        $p95=0
        for($delta=0;$delta -le 255;$delta++){
            $seen+=$histogram[$delta]
            if($seen -ge $p95Target){$p95=$delta;break}
        }
        [pscustomobject]@{
            Width=$Width; Height=$Height; ChannelTolerance=$ChannelTolerance
            ChangedPixelsOverTolerance=$changed
            ChangedPixelFraction=[Math]::Round($changed/([long]$Width*$Height),6)
            MeanAbsoluteRgbChannelDelta=[Math]::Round($sum/$count,4)
            P95PixelMaxChannelDelta=$p95
            MaxPixelMaxChannelDelta=$max
        }
    } finally {$candidate.Dispose()}
} finally {$reference.Dispose()}
