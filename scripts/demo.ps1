# Demo helper: every input and shot checks that the demo's window is in front.
param([string]$Steps, [string]$DemoArgs = '--demo --light --open=1', [string]$Out)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public class W {
 [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int t,bool r);
 [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int c);
 [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
 [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);
 [DllImport("user32.dll")] public static extern void mouse_event(uint f,uint x,uint y,int d,UIntPtr e);
 [DllImport("user32.dll")] public static extern void keybd_event(byte v,byte s,uint f,UIntPtr e);
 public struct R { public int L,T,Rt,B; }
}
'@
[void][W]::SetProcessDPIAware()
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target\release\naomirust-desktop.exe"
if ($env:EXE) { $exe = $env:EXE }
if (($DemoArgs -split ' ') -notcontains '--demo') { Write-Output 'REFUSED: no --demo, this would open the real account'; exit 3 }
$p = Start-Process $exe -ArgumentList $DemoArgs -PassThru -WorkingDirectory $root
function Guard {
  $q = 0; [void][W]::GetWindowThreadProcessId([W]::GetForegroundWindow(), [ref]$q)
  if ($q -ne $p.Id) { Write-Output "ABORT: foreground is not the demo"; Stop-Process -Id $p.Id -ErrorAction SilentlyContinue; exit 2 }
}
Start-Sleep -Milliseconds 3500
$p.Refresh(); $h = $p.MainWindowHandle
for ($i = 0; $i -lt 40 -and $h -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 250; $p.Refresh(); $h = $p.MainWindowHandle }
if ($h -eq [IntPtr]::Zero) { Write-Output 'NO WINDOW'; Stop-Process -Id $p.Id -ErrorAction SilentlyContinue; exit 4 }
[void][W]::ShowWindow($h, 9); [void][W]::MoveWindow($h, 60, 30, 1300, 900, $true)
[void][W]::SetForegroundWindow($h); Start-Sleep -Milliseconds 900
$script:r = New-Object W+R; [void][W]::GetWindowRect($h, [ref]$script:r)
function At($x,$y) { Guard; [void][W]::SetCursorPos($script:r.L + $x, $script:r.T + $y); Start-Sleep -Milliseconds 40 }
foreach ($s in ($Steps -split ';')) {
  $a = $s.Trim() -split ' '
  switch ($a[0]) {
    'move'  { At ([int]$a[1]) ([int]$a[2]) }
    'down'  { At ([int]$a[1]) ([int]$a[2]); [W]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
    'up'    { Guard; [W]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 350 }
    'rel'   { Guard; [W]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
    'click' { At ([int]$a[1]) ([int]$a[2]); [W]::mouse_event(2,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [W]::mouse_event(4,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 400 }
    'right' { At ([int]$a[1]) ([int]$a[2]); [W]::mouse_event(8,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [W]::mouse_event(16,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 500 }
    'wheel' { At ([int]$a[1]) ([int]$a[2]); [W]::mouse_event(0x800,0,0,[int]$a[3],[UIntPtr]::Zero); Start-Sleep -Milliseconds 400 }
    'kdown' { Guard; [W]::keybd_event([byte]$a[1],0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80 }
    'kup'   { [W]::keybd_event([byte]$a[1],0,2,[UIntPtr]::Zero); Start-Sleep -Milliseconds 80 }
    'middle' { At ([int]$a[1]) ([int]$a[2]); Guard; [W]::mouse_event(0x20,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [W]::mouse_event(0x40,0,0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
    'key'   { Guard; [W]::keybd_event([byte]$a[1],0,0,[UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [W]::keybd_event([byte]$a[1],0,2,[UIntPtr]::Zero); Start-Sleep -Milliseconds 400 }
    'text'  { Guard; Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait($s.Trim().Substring(5)); Start-Sleep -Milliseconds 400 }
    'rect'  { [void][W]::GetWindowRect($h, [ref]$script:r); Write-Output "rect $($script:r.L) $($script:r.T) $($script:r.Rt) $($script:r.B)" }
    'screen' { Add-Type -AssemblyName System.Windows.Forms; $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $script:r.L = $b.Left; $script:r.T = $b.Top; $script:r.Rt = $b.Right; $script:r.B = $b.Bottom; Write-Output "screen $($b.Width) $($b.Height)" }
    'size'  { [void][W]::MoveWindow($h, [int]$a[1], [int]$a[2], [int]$a[3], [int]$a[4], $true); Start-Sleep -Milliseconds 500; [void][W]::GetWindowRect($h, [ref]$script:r) }
    'wait'  { Start-Sleep -Milliseconds ([int]$a[1]) }
    'shot'  { Guard; $w = $script:r.Rt - $script:r.L; $t = $script:r.B - $script:r.T
              $b = New-Object Drawing.Bitmap $w,$t; $g = [Drawing.Graphics]::FromImage($b)
              $g.CopyFromScreen($script:r.L,$script:r.T,0,0,$b.Size); $b.Save("$Out\$($a[1]).png"); $g.Dispose(); $b.Dispose() }
  }
}
if ($p.HasExited) { Write-Output "EXITED $($p.ExitCode)" } else { Stop-Process -Id $p.Id; Write-Output "OK" }
