// Disposable Windows console fixture, not product process supervision.
using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
class CredentialConsole {
    [DllImport("kernel32.dll")] static extern bool SetConsoleCtrlHandler(IntPtr handler, bool add);
    [DllImport("kernel32.dll")] static extern bool GenerateConsoleCtrlEvent(uint kind, uint group);
    static int Main(string[] args) {
        SetConsoleCtrlHandler(IntPtr.Zero, false);
        var info = new ProcessStartInfo(args[0], "--config \"" + args[1] + "\" run --business-ingress \"" + args[3] + "\"");
        info.UseShellExecute = false;
        info.RedirectStandardOutput = true;
        info.RedirectStandardError = true;
        using (var child = Process.Start(info)) {
            File.WriteAllText(args[2] + ".pid", child.Id.ToString());
            var output = child.StandardOutput.ReadToEndAsync();
            var errors = child.StandardError.ReadToEndAsync();
            SetConsoleCtrlHandler(IntPtr.Zero, true);
            Thread.Sleep(int.Parse(args[4]));
            bool sent = GenerateConsoleCtrlEvent(0, 0);
            bool stopped = child.WaitForExit(15000);
            if (!stopped) {
                var cleanup = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "taskkill.exe"), "/PID " + child.Id + " /T /F");
                cleanup.UseShellExecute = false; cleanup.CreateNoWindow = true;
                using (var killer = Process.Start(cleanup)) { killer.WaitForExit(); }
                child.WaitForExit();
            }
            File.WriteAllText(args[2] + ".out", output.Result);
            File.WriteAllText(args[2] + ".err", errors.Result);
            File.WriteAllText(args[2] + ".result", "sent=" + sent + " stopped=" + stopped + " exit=" + child.ExitCode);
            return sent && stopped ? child.ExitCode : 2;
        }
    }
}
