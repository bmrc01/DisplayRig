# Shared XAML subset used by the Button and CheckBox template emitters.
$WinUiXamlNamespace = 'http://schemas.microsoft.com/winfx/2006/xaml'

function Read-WinUiXaml([string]$Uri,[string]$SourcePath) {
    $document=[System.Xml.XmlDocument]::new()
    $document.XmlResolver=$null
    if($SourcePath){$document.Load((Resolve-Path -LiteralPath $SourcePath).Path)}else{
        $response=Invoke-WebRequest $Uri
        $document.LoadXml([Text.Encoding]::UTF8.GetString($response.RawContentStream.ToArray()).TrimStart([char]0xFEFF))
    }
    if($document.DocumentElement.LocalName -cne 'ResourceDictionary'){throw 'Expected a XAML ResourceDictionary'}
    return ,$document
}
function One($items,$name){
    $a=@($items)
    if($a.Count -ne 1){throw "Expected one $name, got $($a.Count)"}
    $a[0]
}
function Key($node,$kind,$name){
    $node.ChildNodes | Where-Object {$_.LocalName -ceq $kind -and $_.GetAttribute('Key',$WinUiXamlNamespace) -ceq $name}
}
function Resource($value){
    if($value -cnotmatch '^\{(?:ThemeResource|StaticResource) (\w+)\}$'){throw "Unsupported resource $value"}
    $Matches[1]
}
function Dip($value){
    if($value -notmatch '^-?\d+(?:\.\d+)?$'){throw "Unsupported DIP $value"}
    if($value.Contains('.')){$value}else{"${value}.0"}
}
function Immediate-Resource($state,[string]$target,[string]$property){
    $anims=@($state.SelectNodes('.//*[local-name()="ObjectAnimationUsingKeyFrames"]') | Where-Object {
        $_.GetAttribute('Storyboard.TargetName') -ceq $target -and $_.GetAttribute('Storyboard.TargetProperty') -ceq $property
    })
    $timeline=One $anims "$target.$property timeline"
    Assert-WinUiImmediateMotion $timeline "$target.$property"
    Assert-WinUiTimelineAttributes $timeline.ParentNode "$target.$property storyboard" @()
    $frame=One @($timeline.SelectNodes('./*[local-name()="DiscreteObjectKeyFrame"]')) "$target.$property keyframe"
    if($frame.GetAttribute('KeyTime') -cne '0'){throw "Unsupported key time ($target.$property)"}
    Resource ($frame.GetAttribute('Value'))
}
function Write-WinUiRust([string[]]$Lines,[string]$Output,[bool]$Check){
    $generated=[string]::Join("`n",$Lines)+"`n"
    $formatted=@($generated | & rustfmt --edition 2024 --emit stdout)
    if($LASTEXITCODE -ne 0){throw 'rustfmt rejected generated source.'}
    $generated=[string]::Join("`n",$formatted)+"`n"
    if($Check){
        if(!(Test-Path -LiteralPath $Output) -or (Get-Content -LiteralPath $Output -Raw).Replace("`r`n","`n") -cne $generated){
            throw "Generated WinUI artifact differs: $(Split-Path $Output -Leaf)"
        }
        "Generated $(Split-Path $Output -Leaf) matches."
    }else{
        [IO.File]::WriteAllText($Output,$generated)
        "Generated $(Split-Path $Output -Leaf)."
    }
}

# A theme alias may name a brush in its own dictionary or a common dictionary.
function Resolve-WinUiResourceNode($dictionaries, [string]$name, [string]$kind, [string[]]$seen=@()) {
    if ($seen -ccontains $name) { throw "Recursive XAML resource alias $name" }
    foreach ($dict in $dictionaries) {
        $nodes=@($dict.ChildNodes | Where-Object {
            $_ -is [System.Xml.XmlElement] -and $_.GetAttribute('Key',$WinUiXamlNamespace) -ceq $name
        })
        if (!$nodes.Count) { continue }
        $node=One $nodes $name
        if ($node.LocalName -ceq 'StaticResource') {
            return Resolve-WinUiResourceNode $dictionaries ($node.GetAttribute('ResourceKey')) $kind ($seen + $name)
        }
        if (($kind -csplit '\|') -cnotcontains $node.LocalName) { throw "Expected $kind for $name, got $($node.LocalName)" }
        return ,$node
    }
    throw "Missing XAML resource $name"
}
function WinUi-Rgba([string]$value) {
    if($value -match '^#([a-f0-9]{2})([a-f0-9]{6})$'){return ('rgba(0x'+$Matches[2]+$Matches[1]+')').ToLowerInvariant()}
    if($value -match '^#([a-f0-9]{6})$'){return ('rgba(0x'+$Matches[1]+'ff)').ToLowerInvariant()}
    throw "Unsupported WinUI color $value"
}
# Two-stop vertical, absolute DIP ramps; reject transforms we cannot paint.
function WinUi-VerticalBorder($dictionaries,[string]$name) {
    $g=Resolve-WinUiResourceNode $dictionaries $name 'LinearGradientBrush'
    if ($g.GetAttribute('MappingMode') -cne 'Absolute' -or $g.GetAttribute('StartPoint') -cne '0,0') {
        throw "Unsupported gradient origin or mapping for $name"
    }
    $end=$g.GetAttribute('EndPoint').Split(',')
    if ($end.Count -ne 2 -or $end[0] -cne '0' -or [double]$end[1] -le 0) { throw "Unsupported gradient end for $name" }
    $fromBottom=$false
    $transform=@($g.SelectNodes('./*[local-name()="LinearGradientBrush.RelativeTransform"]/*'))
    if ($transform.Count) {
        if ($transform.Count -ne 1 -or $transform[0].LocalName -cne 'ScaleTransform' -or
            $transform[0].GetAttribute('ScaleY') -cne '-1' -or $transform[0].GetAttribute('CenterY') -cne '0.5' -or
            @($transform[0].Attributes).Count -ne 2) { throw "Unsupported gradient transform for $name" }
        $fromBottom=$true
    }
    $stops=@($g.SelectNodes('./*[local-name()="LinearGradientBrush.GradientStops"]/*'))
    if ($stops.Count -ne 2 -or @($stops | Where-Object {$_.LocalName -cne 'GradientStop'}).Count) { throw "Expected two gradient stops for $name" }
    $colors=@()
    $offsets=@()
    foreach($stop in $stops) {
        $offsets+=Dip ($stop.GetAttribute('Offset'))
        $color=$stop.GetAttribute('Color')
        if ($color.StartsWith('{')) {
            $color=(Resolve-WinUiResourceNode $dictionaries (Resource $color) 'Color').InnerText.Trim()
        }
        $colors+=WinUi-Rgba $color
    }
    if([double]$offsets[0] -lt 0 -or [double]$offsets[1] -gt 1 -or [double]$offsets[0] -ge [double]$offsets[1]) { throw "Unsupported stop offsets for $name" }
    "ControlBorder::LinearElevation { span: $(Dip $end[1]), from_bottom: $($fromBottom.ToString().ToLowerInvariant()), stops: [($($offsets[0]), $($colors[0])), ($($offsets[1]), $($colors[1]))] }"
}


function Assert-WinUiTimelineAttributes($node,[string]$name,[string[]]$allowed) {
    foreach ($attr in $node.Attributes) {
        if($allowed -cnotcontains $attr.Name){throw "Unsupported timeline attribute '$($attr.Name)' on $name"}
    }
}
function WinUi-TimelineValue([string]$value,$dictionaries) {
    if (!$value.StartsWith('{')) { return $value }
    (Resolve-WinUiResourceNode $dictionaries (Resource $value) 'String|Double').InnerText.Trim()
}
function WinUi-Milliseconds([string]$value,$dictionaries,[string]$label) {
    $raw=WinUi-TimelineValue $value $dictionaries
    if($raw -ceq '0'){return [long]0}
    $span=[TimeSpan]::Parse($raw,[Globalization.CultureInfo]::InvariantCulture)
    if($span.TotalMilliseconds -lt 0 -or $span.TotalMilliseconds -ne [Math]::Truncate($span.TotalMilliseconds)){
        throw "Unsupported timeline time for $label"
    }
    [long]$span.TotalMilliseconds
}
function Find-WinUiAnimation($node,[string]$label,[string]$target,[string]$property) {
    $storyboard=One @($node.SelectNodes('./*[local-name()="Storyboard"]')) "storyboard $label"
    Assert-WinUiTimelineAttributes $storyboard $label @()
    One @($storyboard.ChildNodes | Where-Object {
        $_ -is [System.Xml.XmlElement] -and $_.GetAttribute('Storyboard.TargetName') -ceq $target -and
        $_.GetAttribute('Storyboard.TargetProperty') -ceq $property
    }) "animation $label"
}
# Bare DoubleAnimation with an explicit To uses linear interpolation.
function Read-WinUiDoubleAnimation($node,[string]$label,[string]$target,[string]$property,$dictionaries) {
    $animation=Find-WinUiAnimation $node $label $target $property
    if($animation.LocalName -cne 'DoubleAnimation' -or $animation.SelectSingleNode('./*')){throw "Unsupported double animation for $label"}
    Assert-WinUiTimelineAttributes $animation $label @('Storyboard.TargetName','Storyboard.TargetProperty','BeginTime','Duration','To')
    $begin=if($animation.HasAttribute('BeginTime')){WinUi-Milliseconds ($animation.GetAttribute('BeginTime')) $dictionaries $label}else{0}
    [pscustomobject]@{Value=Dip (WinUi-TimelineValue ($animation.GetAttribute('To')) $dictionaries); Milliseconds=WinUi-Milliseconds ($animation.GetAttribute('Duration')) $dictionaries $label; BeginMilliseconds=$begin; Spline=@('0.0','0.0','1.0','1.0')}
}
function Find-WinUiStateGroup($template,[string]$group,[string]$target) {
    $groups=@($template.SelectNodes('.//*[local-name()="VisualStateGroup"]') | Where-Object {
        $_.GetAttribute('Name',$WinUiXamlNamespace) -ceq $group -and
        @($_.SelectNodes('.//*[@Storyboard.TargetName]') | Where-Object {$_.GetAttribute('Storyboard.TargetName') -ceq $target}).Count
    })
    One $groups "visual state group $group targeting $target"
}
# A single spline frame interpolated from the previously presented value.
# Other timeline types, transitions, delays and repeated animation fail closed.
function Read-WinUiStateTimeline($group,[string]$state,[string]$target,[string]$property,$dictionaries) {
    $label="$($group.GetAttribute('Name',$WinUiXamlNamespace))/$state/$target.$property"
    if($group.SelectSingleNode('./*[local-name()="VisualStateGroup.Transitions"]/*')){throw "Unsupported group transitions for $label"}
    $node=One @($group.SelectNodes('./*[local-name()="VisualState"]') | Where-Object {
        $_.GetAttribute('Name',$WinUiXamlNamespace) -ceq $state
    }) "state $label"
    Read-WinUiStoryFrame $node $label $target $property $dictionaries
}

function Read-WinUiStoryFrame($node,[string]$label,[string]$target,[string]$property,$dictionaries,[switch]$Linear,[switch]$InitialFrame,[switch]$AllowDelay) {
    $animation=Find-WinUiAnimation $node $label $target $property
    if($animation.LocalName -cne 'DoubleAnimationUsingKeyFrames'){throw "Unsupported animation for $label"}
    $allowed=@('Storyboard.TargetName','Storyboard.TargetProperty','EnableDependentAnimation')
    if($AllowDelay){$allowed+='BeginTime'}
    Assert-WinUiTimelineAttributes $animation $label $allowed
    $begin=if($animation.HasAttribute('BeginTime')){WinUi-Milliseconds ($animation.GetAttribute('BeginTime')) $dictionaries $label}else{0}
    $frames=@($animation.ChildNodes | Where-Object {$_ -is [System.Xml.XmlElement]})
    $initial=$null
    if($InitialFrame) {
        if($frames.Count -ne 2 -or $frames[0].LocalName -cne 'DiscreteDoubleKeyFrame'){throw "Expected an initial discrete frame for $label"}
        Assert-WinUiTimelineAttributes $frames[0] $label @('KeyTime','Value')
        $start=[TimeSpan]::Parse($frames[0].GetAttribute('KeyTime'),[Globalization.CultureInfo]::InvariantCulture)
        if($start.TotalMilliseconds -ne 0){throw "Unsupported initial time for $label"}
        $initial=Dip ($frames[0].GetAttribute('Value'))
        $frame=$frames[1]
    } else {
        $frame=One $frames "keyframe $label"
    }
    $kind=if($Linear){'LinearDoubleKeyFrame'}else{'SplineDoubleKeyFrame'}
    if($frame.LocalName -cne $kind){throw "Unsupported keyframe for $label"}
    Assert-WinUiTimelineAttributes $frame $label @('KeyTime','KeySpline','Value')
    $duration=[TimeSpan]::Parse((WinUi-TimelineValue ($frame.GetAttribute('KeyTime')) $dictionaries),[Globalization.CultureInfo]::InvariantCulture).TotalMilliseconds
    if($duration -le 0 -or $duration -ne [Math]::Truncate($duration)){throw "Unsupported key time for $label"}
    $spline=if($Linear){@('0.0','0.0','1.0','1.0')}else{
        @((WinUi-TimelineValue ($frame.GetAttribute('KeySpline')) $dictionaries).Split(',') | ForEach-Object {Dip $_.Trim()})
    }
    if($spline.Count -ne 4 -or [double]$spline[0] -lt 0 -or [double]$spline[0] -gt 1 -or [double]$spline[2] -lt 0 -or [double]$spline[2] -gt 1){throw "Unsupported spline for $label"}
    [pscustomobject]@{ Value=Dip (WinUi-TimelineValue ($frame.GetAttribute('Value')) $dictionaries); Milliseconds=[long]$duration; Spline=$spline; Initial=$initial; BeginMilliseconds=$begin }
}

function Format-WinUiMotion($frame) {
    $a=$frame.Spline
    "MotionSpec { target: $($frame.Value), duration_ms: $($frame.Milliseconds), curve: (($($a[0]), $($a[1])), ($($a[2]), $($a[3]))) }"
}


# Caller supplies the lookup order (local theme, local root, shared theme, shared root).
function Resolve-WinUiPaint($dictionaries,[string]$name) {
    $node=Resolve-WinUiResourceNode $dictionaries $name 'Color|SolidColorBrush'
    $alpha='1.0'
    $color=$node.InnerText.Trim()
    if($node.LocalName -ceq 'SolidColorBrush'){
        Assert-WinUiTimelineAttributes $node $name @('x:Key','Color','Opacity')
        $color=$node.GetAttribute('Color')
        if($node.HasAttribute('Opacity')){$alpha=Dip ($node.GetAttribute('Opacity'))}
    }
    if([double]$alpha -lt 0 -or [double]$alpha -gt 1){throw "Unsupported opacity for $name"}
    $dynamic=@('SystemAccentColor','SystemAccentColorDark1','SystemAccentColorLight2')
    $visited=@()
    while($color.StartsWith('{')){
        $key=Resource $color
        if($dynamic -ccontains $key){return [pscustomobject]@{Literal=$null; SystemColor=$key; Opacity=$alpha}}
        if($visited -ccontains $key){throw "Recursive XAML color $key"}
        $visited+=$key
        $color=(Resolve-WinUiResourceNode $dictionaries $key 'Color').InnerText.Trim()
    }
    [pscustomobject]@{Literal=(WinUi-Rgba $color); SystemColor=$null; Opacity=$alpha}
}

function Assert-WinUiImmediateMotion($node,[string]$context) {
    $changed=@($node.SelectNodes('descendant-or-self::*[local-name()="VisualTransition" or @BeginTime or @RepeatBehavior or @AutoReverse or @SpeedRatio or (@KeyTime and @KeyTime!="0") or (@Duration and @Duration!="0")]'))
    if($changed.Count){throw "Unsupported non-immediate motion in $context ($($changed[0].LocalName))"}
}
function Assert-WinUiCoverage([string]$asset,[string]$kind,[string[]]$expected,[string[]]$actual) {
    foreach($name in $expected){
        $count=@($actual | Where-Object {$_ -ceq $name}).Count
        if($count -ne 1){throw "$asset requires exactly one $kind '$name', found $count"}
    }
}
