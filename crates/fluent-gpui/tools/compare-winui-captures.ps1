[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ReferencePng,
    [Parameter(Mandatory)][string]$CandidatePng,
    [ValidateRange(0,255)][int]$ChannelTolerance=0,
    [ValidateRange(0.0,1.0)][double]$MaxChangedFraction=0,
    [int]$Left=0,[int]$Top=0,[int]$Width=0,[int]$Height=0
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing.Common
$reference=[Drawing.Bitmap]::new((Resolve-Path -LiteralPath $ReferencePng).Path)
try {
    $candidate=[Drawing.Bitmap]::new((Resolve-Path -LiteralPath $CandidatePng).Path)
    try {
        if($reference.Size -ne $candidate.Size){throw 'Screenshot sizes differ. Capture both at the same DPI and dimensions.'}
        if($Width -eq 0){$Width=$reference.Width-$Left}
        if($Height -eq 0){$Height=$reference.Height-$Top}
        if($Left -lt 0 -or $Top -lt 0 -or $Width -lt 1 -or $Height -lt 1 -or
           $Left+$Width -gt $reference.Width -or $Top+$Height -gt $reference.Height){throw 'Comparison region is outside the images.'}
        [long]$changed=0
        $max=0
        for($y=$Top;$y -lt $Top+$Height;$y++){
            for($x=$Left;$x -lt $Left+$Width;$x++){
                $a=$reference.GetPixel($x,$y)
                $b=$candidate.GetPixel($x,$y)
                $delta=[Math]::Max([Math]::Max([Math]::Abs([int]$a.R-[int]$b.R),[Math]::Abs([int]$a.G-[int]$b.G)),
                                  [Math]::Max([Math]::Abs([int]$a.B-[int]$b.B),[Math]::Abs([int]$a.A-[int]$b.A)))
                if($delta -gt $ChannelTolerance){$changed++}
                $max=[Math]::Max($max,$delta)
            }
        }
        $fraction=$changed/([long]$Width*$Height)
        [pscustomobject]@{ Width=$Width; Height=$Height; PixelsOverTolerance=$changed; ChangedFraction=$fraction; MaxChannelDelta=$max; Pass=($fraction -le $MaxChangedFraction) }
        if($fraction -gt $MaxChangedFraction){throw 'Screenshot comparison exceeded the allowed changed fraction.'}
    } finally {$candidate.Dispose()}
} finally {$reference.Dispose()}
