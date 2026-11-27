# Test helpers for Prism Player / Studio — dot-source:  . .\tools\test\win.ps1
# Captures ONLY our own window (PrintWindow on our HWND, never the desktop — LESSONS #4)
# and sends clicks/keys as window messages, so the user's real mouse and keyboard are not touched.
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System; using System.Runtime.InteropServices; using System.Drawing; using System.Text;
public static class PW {
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern IntPtr PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  public delegate bool EnumProc(IntPtr h, IntPtr p);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, p) => { uint q; GetWindowThreadProcessId(h, out q); if (q == pid && IsWindowVisible(h)) { RECT r; GetWindowRect(h, out r); if (r.R - r.L > 300) { found = h; return false; } } return true; }, IntPtr.Zero);
    return found;
  }
  public static string Title(IntPtr h) { var s = new StringBuilder(512); GetWindowText(h, s, 512); return s.ToString(); }
  public static void Shot(IntPtr h, string path) {
    RECT r; GetClientRect(h, out r);
    using (var bmp = new Bitmap(Math.Max(1, r.R), Math.Max(1, r.B))) {
      using (var g = Graphics.FromImage(bmp)) { var dc = g.GetHdc(); PrintWindow(h, dc, 3); g.ReleaseHdc(dc); }
      bmp.Save(path, System.Drawing.Imaging.ImageFormat.Png);
    }
  }
  static IntPtr XY(int x, int y) { return (IntPtr)((y << 16) | (x & 0xFFFF)); }
  public static void Move(IntPtr h, int x, int y) { PostMessage(h, 0x200, IntPtr.Zero, XY(x, y)); }
  public static void Click(IntPtr h, int x, int y) { Move(h, x, y); System.Threading.Thread.Sleep(60); PostMessage(h, 0x201, (IntPtr)1, XY(x, y)); System.Threading.Thread.Sleep(60); PostMessage(h, 0x202, IntPtr.Zero, XY(x, y)); }
  public static void RClick(IntPtr h, int x, int y) { Move(h, x, y); System.Threading.Thread.Sleep(60); PostMessage(h, 0x204, (IntPtr)2, XY(x, y)); System.Threading.Thread.Sleep(60); PostMessage(h, 0x205, IntPtr.Zero, XY(x, y)); }
  public static void Key(IntPtr h, int vk) { PostMessage(h, 0x100, (IntPtr)vk, (IntPtr)1); System.Threading.Thread.Sleep(40); PostMessage(h, 0x101, (IntPtr)vk, (IntPtr)unchecked((int)0xC0000001)); }
  public static void Close(IntPtr h) { PostMessage(h, 0x10, IntPtr.Zero, IntPtr.Zero); }
}
"@
$AppDir = "C:\Users\pigvi\OneDrive\Desktop\Program_Size\prism-media\app"
$Media = "$env:USERPROFILE\PrismMediaBuild\testmedia"
$Shots = "$env:USERPROFILE\PrismMediaBuild\shots"
New-Item -ItemType Directory -Force $Shots | Out-Null

function Start-Prism([string]$app, [string[]]$argv = @(), [hashtable]$envs = @{}) {
  $psi = New-Object System.Diagnostics.ProcessStartInfo "$AppDir\prism-$app.exe"
  $psi.Arguments = ($argv | ForEach-Object { '"' + $_ + '"' }) -join ' '
  $psi.WorkingDirectory = $AppDir
  $psi.UseShellExecute = $false
  if (-not $envs.ContainsKey('PRISM_THEME')) { $psi.EnvironmentVariables['PRISM_THEME'] = 'light' }
  if (-not $envs.ContainsKey('PRISM_LANG')) { $psi.EnvironmentVariables['PRISM_LANG'] = 'th' }
  foreach ($k in $envs.Keys) { $psi.EnvironmentVariables[$k] = $envs[$k] }
  $p = [System.Diagnostics.Process]::Start($psi)
  for ($i = 0; $i -lt 60; $i++) { Start-Sleep -Milliseconds 250; $h = [PW]::Find([uint32]$p.Id); if ($h -ne [IntPtr]::Zero) { break } }
  [pscustomobject]@{ P = $p; H = $h }
}
function Save-Shot($w, [string]$name) { $f = "$Shots\$name.png"; [PW]::Shot($w.H, $f); $f }
function Stop-Prism($w) { [PW]::Close($w.H); if (-not $w.P.WaitForExit(8000)) { "WARN: did not exit, killing"; $w.P.Kill() } else { "exit code $($w.P.ExitCode)" } }
