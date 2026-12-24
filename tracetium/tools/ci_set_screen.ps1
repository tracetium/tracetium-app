# GitHub's Windows machines start with a 1024 x 768 screen. The ui-scripts need the 1280 x 800 window of the app (labels,
# docked panels and zoom steps differ in a smaller one), so the installed-app test sets 1920 x 1080 first.
# Usage: ci_set_screen.ps1 [-Width 1920] [-Height 1080]   (exit 1 when the screen does not have that size afterwards)
param([uint32]$Width = 1920, [uint32]$Height = 1080)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class TrScreen {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct DevMode {
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string device;
    public ushort specVersion, driverVersion, size, driverExtra; public uint fields;
    public int x, y; public uint orientation, fixedOutput; public short color, duplex, yResolution, ttOption, collate;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string form;
    public ushort logPixels; public uint bitsPerPel, width, height, flags, frequency;
    public uint icmMethod, icmIntent, mediaType, ditherType, reserved1, reserved2, panningWidth, panningHeight;
  }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettingsW(string device, int mode, ref DevMode m);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsW(ref DevMode m, uint flags);
  static DevMode Current() {
    var m = new DevMode(); m.size = (ushort)Marshal.SizeOf(typeof(DevMode));
    EnumDisplaySettingsW(null, -1, ref m); return m;
  }
  public static string Size() { var m = Current(); return m.width + "x" + m.height; }
  // 0x180000 = DM_PELSWIDTH | DM_PELSHEIGHT, 1 = CDS_UPDATEREGISTRY
  public static int Set(uint w, uint h) { var m = Current(); m.width = w; m.height = h; m.fields = 0x180000; return ChangeDisplaySettingsW(ref m, 1); }
}
"@
$before = [TrScreen]::Size()
$code = [TrScreen]::Set($Width, $Height)
Start-Sleep -Seconds 2
$now = [TrScreen]::Size()
Write-Host "screen $before -> $now (ChangeDisplaySettings $code)"
if ($now -ne "${Width}x$Height") { Write-Host "::error::the screen is $now, wanted ${Width}x$Height"; exit 1 }
exit 0
