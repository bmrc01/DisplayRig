# Captures clean Microsoft Store screenshots of DisplayRig across Windows 11 themes.
# Automatically saves and restores the current wallpaper, light/dark mode, and minimized windows.
param(
    [string]$OutputDir = 'store/media',
    [string[]]$Scenes = @('profiles', 'layout', 'tray', 'hdr', 'shortcuts', 'settings'),
    [string]$Binary = 'target/debug/displayrig.exe',
    [switch]$KeepOpenWindows
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class DesktopCaptureNative {
    public const int SPI_SETDESKWALLPAPER = 0x0014;
    public const int SPIF_UPDATEINIFILE = 0x01;
    public const int SPIF_SENDCHANGE = 0x02;
    public const uint WM_SETTINGCHANGE = 0x001A;
    public const uint SMTO_ABORTIFHUNG = 0x0002;
    public static readonly IntPtr HWND_BROADCAST = new IntPtr(0xFFFF);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool SystemParametersInfoW(int uiAction, int uiParam, string pvParam, int fWinIni);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern IntPtr SendMessageTimeoutW(
        IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam,
        uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);

    public static void SetDpiAware() {
        SetProcessDpiAwarenessContext(new IntPtr(-4)); // PER_MONITOR_AWARE_V2
    }

    public static void SetWallpaper(string path) {
        if (!SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, path, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE)) {
            throw new InvalidOperationException("Failed to set wallpaper: " + path);
        }
    }

    public static void BroadcastThemeChange() {
        UIntPtr result;
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, UIntPtr.Zero, "ImmersiveColorSet", SMTO_ABORTIFHUNG, 2000, out result);
    }
}
'@

[DesktopCaptureNative]::SetDpiAware()

$exe = Resolve-Path -LiteralPath $Binary
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

# Relative 16:9 crop fractions (designed for 2560x1440 primary screen) scaled cleanly to 1920x1080.
$sceneSpecs = @(
    @{ Id = 'profiles';  File = '01-profiles.png';  Theme = 'Windows (Escuro)';    Wallpaper = 'C:\Windows\Web\Wallpaper\Windows\img19.jpg'; Light = 0; Crop = @((410/2560),  (210/1440), (1664/2560), (936/1440))  }
    @{ Id = 'layout';    File = '02-layout.png';    Theme = 'Brilho';              Wallpaper = 'C:\Windows\Web\Wallpaper\ThemeA\img20.jpg';  Light = 0; Crop = @((224/2560),  (90/1440),  (2112/2560), (1188/1440)) }
    @{ Id = 'tray';      File = '03-tray.png';      Theme = 'Movimento Capturado'; Wallpaper = 'C:\Windows\Web\Wallpaper\ThemeB\img24.jpg';  Light = 0; Crop = @((1360/2560), (765/1440), (1200/2560), (675/1440))  }
    @{ Id = 'hdr';       File = '04-hdr.png';       Theme = 'Brilho';              Wallpaper = 'C:\Windows\Web\Wallpaper\ThemeA\img22.jpg';  Light = 0; Crop = @((496/2560),  (240/1440), (1568/2560), (882/1440))  }
    @{ Id = 'shortcuts'; File = '05-shortcuts.png'; Theme = 'Windows (Claro)';     Wallpaper = 'C:\Windows\Web\Wallpaper\Windows\img0.jpg';  Light = 1; Crop = @((320/2560),  (355/1440), (1920/2560), (1080/1440)) }
    @{ Id = 'settings';  File = '06-settings.png';  Theme = 'Fluxo';               Wallpaper = 'C:\Windows\Web\Wallpaper\ThemeD\img32.jpg';  Light = 1; Crop = @((192/2560),  (65/1440),  (2176/2560), (1224/1440)) }
)

$selected = @($sceneSpecs | Where-Object { $Scenes -contains $_.Id })
if ($selected.Count -eq 0) {
    throw "No matching scenes selected."
}

$personalizeKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
$desktopKey = 'HKCU:\Control Panel\Desktop'
$origWallpaper = (Get-ItemProperty -Path $desktopKey -Name Wallpaper).Wallpaper
$origAppsLight = (Get-ItemProperty -Path $personalizeKey -Name AppsUseLightTheme).AppsUseLightTheme
$origSysLight = (Get-ItemProperty -Path $personalizeKey -Name SystemUsesLightTheme).SystemUsesLightTheme

function Set-ThemeMode([int]$Light) {
    Set-ItemProperty -Path $personalizeKey -Name AppsUseLightTheme -Value $Light -Type DWord
    Set-ItemProperty -Path $personalizeKey -Name SystemUsesLightTheme -Value $Light -Type DWord
    [DesktopCaptureNative]::BroadcastThemeChange()
}

function Capture-CroppedDesktop([string]$DestinationPath, [double[]]$CropFractions) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $raw = New-Object System.Drawing.Bitmap($bounds.Width, $bounds.Height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    try {
        $gRaw = [System.Drawing.Graphics]::FromImage($raw)
        try {
            $gRaw.CopyFromScreen($bounds.Left, $bounds.Top, 0, 0, $bounds.Size, [System.Drawing.CopyPixelOperation]::SourceCopy)
        } finally {
            $gRaw.Dispose()
        }

        $cx = [int][math]::Round($bounds.Width * $CropFractions[0])
        $cy = [int][math]::Round($bounds.Height * $CropFractions[1])
        $cw = [int][math]::Round($bounds.Width * $CropFractions[2])
        $ch = [int][math]::Round($bounds.Height * $CropFractions[3])

        $dst = New-Object System.Drawing.Bitmap(1920, 1080, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        try {
            $gDst = [System.Drawing.Graphics]::FromImage($dst)
            try {
                $gDst.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                $gDst.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
                $gDst.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                $gDst.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
                $srcRect = New-Object System.Drawing.Rectangle($cx, $cy, $cw, $ch)
                $dstRect = New-Object System.Drawing.Rectangle(0, 0, 1920, 1080)
                $gDst.DrawImage($raw, $dstRect, $srcRect, [System.Drawing.GraphicsUnit]::Pixel)
            } finally {
                $gDst.Dispose()
            }
            $dst.Save($DestinationPath, [System.Drawing.Imaging.ImageFormat]::Png)
        } finally {
            $dst.Dispose()
        }
    } finally {
        $raw.Dispose()
    }
}

$shell = New-Object -ComObject Shell.Application
$minimized = $false

try {
    if (-not $KeepOpenWindows) {
        $shell.MinimizeAll()
        $minimized = $true
        Start-Sleep -Milliseconds 600
    }

    foreach ($spec in $selected) {
        if (-not (Test-Path -LiteralPath $spec.Wallpaper)) {
            throw "Wallpaper not found: $($spec.Wallpaper)"
        }
        Write-Host "Capturing $($spec.File) [$($spec.Theme)]..."
        Set-ThemeMode $spec.Light
        [DesktopCaptureNative]::SetWallpaper($spec.Wallpaper)
        Start-Sleep -Milliseconds 1300

        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $exe.Path
        $psi.Arguments = "--store-scene=$($spec.Id)"
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $proc = [System.Diagnostics.Process]::Start($psi)
        try {
            Start-Sleep -Milliseconds 1600
            if ($proc.HasExited) {
                $errOut = $proc.StandardError.ReadToEnd()
                throw "Preview process exited early for scene '$($spec.Id)' with code $($proc.ExitCode): $errOut"
            }
            $outPath = Join-Path (Resolve-Path $OutputDir).Path $spec.File
            Capture-CroppedDesktop $outPath $spec.Crop
            Write-Host "  Saved $outPath"
        } finally {
            if (-not $proc.HasExited) {
                $proc.Kill()
                $proc.WaitForExit(3000) | Out-Null
            }
            $proc.Dispose()
            Start-Sleep -Milliseconds 300
        }
    }
} finally {
    Write-Host 'Restoring original desktop theme and wallpaper...'
    Set-ItemProperty -Path $personalizeKey -Name AppsUseLightTheme -Value $origAppsLight -Type DWord
    Set-ItemProperty -Path $personalizeKey -Name SystemUsesLightTheme -Value $origSysLight -Type DWord
    [DesktopCaptureNative]::BroadcastThemeChange()
    if ($origWallpaper -and (Test-Path -LiteralPath $origWallpaper)) {
        [DesktopCaptureNative]::SetWallpaper($origWallpaper)
    }
    if ($minimized) {
        Start-Sleep -Milliseconds 400
        $shell.UndoMinimizeALL()
    }
}
