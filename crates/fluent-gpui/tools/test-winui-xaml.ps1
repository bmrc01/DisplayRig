$ErrorActionPreference='Stop'
. (Join-Path $PSScriptRoot 'winui-xaml.ps1')
function Expect-Error([scriptblock]$action,[string]$message){
    try { & $action | Out-Null }
    catch { if($_.Exception.Message -like "*$message*"){return}; throw }
    throw "Expected error containing '$message'"
}

[xml]$motion=@'
<ResourceDictionary xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
  <x:String x:Key="Fast">00:00:00.167</x:String>
  <x:String x:Key="Ease">0,0,0,1</x:String>
  <VisualStateGroup x:Name="CommonStates">
    <VisualState x:Name="Normal"><Storyboard>
      <DoubleAnimationUsingKeyFrames Storyboard.TargetName="Knob" Storyboard.TargetProperty="ScaleX">
        <SplineDoubleKeyFrame KeyTime="{StaticResource Fast}" KeySpline="{StaticResource Ease}" Value="0.86" />
      </DoubleAnimationUsingKeyFrames>
    </Storyboard></VisualState>
    <VisualState x:Name="Disabled"><Storyboard>
      <DoubleAnimationUsingKeyFrames Storyboard.TargetName="Knob" Storyboard.TargetProperty="ScaleX">
        <SplineDoubleKeyFrame KeyTime="{StaticResource Fast}" KeySpline="{StaticResource Ease}" Value="1.167" />
      </DoubleAnimationUsingKeyFrames>
    </Storyboard></VisualState>
  </VisualStateGroup>
</ResourceDictionary>
'@
$group=Find-WinUiStateGroup $motion.DocumentElement 'CommonStates' 'Knob'
$base=Read-WinUiStateTimeline $group 'Normal' 'Knob' 'ScaleX' @($motion.DocumentElement)
if($base.Value -cne '0.86' -or $base.Milliseconds -ne 167 -or ($base.Spline -join ',') -cne '0.0,0.0,0.0,1.0'){throw 'Timeline values not preserved'}
$frames=@($group.SelectNodes('.//*[local-name()="SplineDoubleKeyFrame"]'))
$a=$frames[0].GetAttribute('Value'); $b=$frames[1].GetAttribute('Value')
$frames[0].SetAttribute('Value',$b); $frames[1].SetAttribute('Value',$a)
$swapped=Read-WinUiStateTimeline $group 'Normal' 'Knob' 'ScaleX' @($motion.DocumentElement)
if((Format-WinUiMotion $base) -ceq (Format-WinUiMotion $swapped) -or $swapped.Value -cne '1.167'){throw 'An equal-set swap was ignored'}
$frames[0].ParentNode.SetAttribute('BeginTime','0:0:0.1')
Expect-Error { Read-WinUiStateTimeline $group 'Normal' 'Knob' 'ScaleX' @($motion.DocumentElement) } 'Unsupported timeline attribute'


# Delays are opt-in: preserve them where needed without weakening strict exporters.
$normalState=$group.SelectSingleNode('./*[local-name()="VisualState"]')
$delay=Read-WinUiStoryFrame $normalState 'delayed spline' 'Knob' 'ScaleX' @($motion.DocumentElement) -AllowDelay
if($delay.BeginMilliseconds -ne 100){throw 'Spline delay was lost'}
$frames[0].ParentNode.SetAttribute('BeginTime','0:0:0.4')
$changed=Read-WinUiStoryFrame $normalState 'changed delay' 'Knob' 'ScaleX' @($motion.DocumentElement) -AllowDelay
if($changed.BeginMilliseconds -ne 400 -or $changed.Milliseconds -ne $delay.Milliseconds){throw 'Changing delay changed easing duration'}
[xml]$opacity=@'
<ResourceDictionary xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
  <x:String x:Key="FadeTime">00:00:00.083</x:String>
  <x:String x:Key="Wait">00:00:00.400</x:String>
  <VisualState><Storyboard><DoubleAnimation Storyboard.TargetName="Track" Storyboard.TargetProperty="Opacity" BeginTime="{StaticResource Wait}" Duration="{StaticResource FadeTime}" To="1" /></Storyboard></VisualState>
</ResourceDictionary>
'@
$state=$opacity.DocumentElement.LastChild
$fade=Read-WinUiDoubleAnimation $state 'fade' 'Track' 'Opacity' @($opacity.DocumentElement)
if($fade.BeginMilliseconds -ne 400 -or $fade.Milliseconds -ne 83 -or $fade.Value -cne '1.0'){throw 'Track opacity timing was lost'}
$state.FirstChild.FirstChild.SetAttribute('AutoReverse','True')
Expect-Error { Read-WinUiDoubleAnimation $state 'fade' 'Track' 'Opacity' @($opacity.DocumentElement) } 'Unsupported timeline attribute'

[xml]$paint=@'
<ResourceDictionary xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml">
  <StaticResource x:Key="Control" ResourceKey="Alias" />
  <StaticResource x:Key="Alias" ResourceKey="Brush" />
  <SolidColorBrush x:Key="Brush" Color="{StaticResource Ink}" Opacity="0.75" />
  <StaticResource x:Key="Loop" ResourceKey="Loop" />
</ResourceDictionary>
'@
[xml]$dark='<ResourceDictionary xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"><Color x:Key="Ink">#E0123456</Color></ResourceDictionary>'
[xml]$light='<ResourceDictionary xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"><Color x:Key="Ink">{ThemeResource SystemAccentColor}</Color></ResourceDictionary>'
$darkInk=Resolve-WinUiPaint @($paint.DocumentElement,$dark.DocumentElement) 'Control'
$lightInk=Resolve-WinUiPaint @($paint.DocumentElement,$light.DocumentElement) 'Control'
if($darkInk.Literal -cne 'rgba(0x123456e0)' -or $darkInk.Opacity -cne '0.75' -or
   $lightInk.SystemColor -cne 'SystemAccentColor' -or $lightInk.Opacity -cne '0.75'){throw 'Brush aliases, opacity, or theme identity were lost'}
Expect-Error { Resolve-WinUiPaint @($paint.DocumentElement) 'Control' } 'Missing XAML resource Ink'
Expect-Error { Resolve-WinUiPaint @($paint.DocumentElement) 'Loop' } 'Recursive XAML resource alias Loop'

[xml]$immediate='<Storyboard><ObjectAnimationUsingKeyFrames><DiscreteObjectKeyFrame KeyTime="0" /></ObjectAnimationUsingKeyFrames></Storyboard>'
Assert-WinUiImmediateMotion $immediate.DocumentElement 'fixture'
$immediate.DocumentElement.FirstChild.SetAttribute('BeginTime','0:0:0.1')
Expect-Error { Assert-WinUiImmediateMotion $immediate.DocumentElement 'fixture' } 'Unsupported non-immediate motion'
Assert-WinUiCoverage 'Expander' 'marker' @('Open_Start','Open_End') @('Open_Start','Open_End','Unused')
Expect-Error { Assert-WinUiCoverage 'Expander' 'marker' @('Open_Start','Open_End') @('Open_Start') } "marker 'Open_End'"
'WinUI XAML fixtures passed (state swap, timing, brush chains, and coverage).'

