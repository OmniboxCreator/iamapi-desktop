# console.ps1 <0 : Ctrl+C, 1 : Ctrl+Pause> <programme> <arguments…> : le joue dans une console neuve, rend sa sortie, ses erreurs et son
# code. À la fin de notre entrée, cet événement part dans cette console, comme si l'utilisateur y tapait.
# Hors des commentaires, aucun accent : sans marque d'ordre des octets, PowerShell 5 lit ce fichier en ANSI.
# `Add-Type` garde un dossier temporaire jusqu'à la fin : ailleurs que dans celui de la commande, que l'essai surveille.
$temp = $env:TEMP; $env:TMP = $env:TEMP = $PSScriptRoot
Add-Type @'
using System.Runtime.InteropServices;
public static class Keys {
  public delegate bool Handler(int kind);
  static readonly Handler deaf = kind => true;
  [DllImport("kernel32.dll")] static extern bool SetConsoleCtrlHandler(Handler handler, bool add);
  [DllImport("kernel32.dll")] static extern bool FreeConsole();
  [DllImport("kernel32.dll")] static extern bool AttachConsole(int process);
  [DllImport("kernel32.dll")] static extern bool GenerateConsoleCtrlEvent(int kind, int group);
  // Sous SSH ou un service, on hérite de l'ordre d'ignorer Ctrl+C, et l'enfant en hériterait aussi.
  public static void Listen() { SetConsoleCtrlHandler(null, false); }
  public static bool Press(int kind, int process) {
    FreeConsole();
    return AttachConsole(process) && SetConsoleCtrlHandler(deaf, true) && GenerateConsoleCtrlEvent(kind, 0);
  }
}
'@
$env:TMP = $env:TEMP = $temp
[Keys]::Listen()
$start = New-Object Diagnostics.ProcessStartInfo $args[1], ($args[2..($args.Count - 1)] -join ' ')
$start.UseShellExecute = $false; $start.CreateNoWindow = $true; $start.RedirectStandardOutput = $true; $start.RedirectStandardError = $true
# Sinon il recevrait notre entrée, et Windows l'y ferait attendre, dès son départ, la fin de notre lecture.
$start.RedirectStandardInput = $true
$child = [Diagnostics.Process]::Start($start); $child.StandardInput.Close()
# Au fil de l'eau : l'essai attend une ligne avant d'interrompre.
$copies = $child.StandardOutput.BaseStream.CopyToAsync([Console]::OpenStandardOutput()), $child.StandardError.BaseStream.CopyToAsync([Console]::OpenStandardError())
[void][Console]::In.ReadLine()
if (-not [Keys]::Press($args[0], $child.Id)) { $child.Kill(); throw 'console : refus de Windows' }
$child.WaitForExit(); [Threading.Tasks.Task]::WaitAll($copies); exit $child.ExitCode
