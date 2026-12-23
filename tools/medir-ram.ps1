# Mede a RAM do Otomori do jeito que o Gerenciador de Tarefas conta (memoria
# privada em uso) e o que segue reservado, com o estado da janela ao lado.
# So le: nao mexe na janela nem no processo.
#
#   powershell -ExecutionPolicy Bypass -File tools\medir-ram.ps1 -Segundos 50
param([int]$Segundos = 50, [int]$Intervalo = 4, [int]$IdProcesso = 0)

Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public class JanelaOtomori {
  delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  public static string Estado(uint pid) {
    string r = "bandeja";
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) {
        var s = new StringBuilder(80); GetClassName(h, s, 80);
        if (s.ToString() == "Tauri Window") r = IsIconic(h) ? "minimizada" : "aberta";
      }
      return true;
    }, IntPtr.Zero);
    return r;
  }
}
'@

$app = if ($IdProcesso) { Get-Process -Id $IdProcesso } else { Get-Process otomori -ErrorAction SilentlyContinue | Select-Object -First 1 }
if (-not $app) { Write-Error 'Otomori nao esta aberto.'; exit 1 }

$inicio = Get-Date
while (((Get-Date) - $inicio).TotalSeconds -lt $Segundos) {
    # A arvore e relida a cada volta: a tela pode nascer ou morrer no meio.
    $todos = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId
    $ids = @([int]$app.Id)
    do {
        $n = $ids.Count
        $ids = @($ids + ($todos | Where-Object { $ids -contains [int]$_.ParentProcessId } | ForEach-Object { [int]$_.ProcessId }) | Select-Object -Unique)
    } while ($ids.Count -gt $n)
    $p = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $ids -contains [int]$_.IDProcess }
    '{0,3:N0}s {1,-10} processos={2} uso={3,4:N0}MB reservado={4,4:N0}MB' -f ((Get-Date) - $inicio).TotalSeconds,
        [JanelaOtomori]::Estado($app.Id), $ids.Count,
        (($p | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB), (($p | Measure-Object PrivateBytes -Sum).Sum / 1MB)
    Start-Sleep $Intervalo
}
