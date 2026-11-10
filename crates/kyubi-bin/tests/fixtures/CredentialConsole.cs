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
        string command = "--config \"" + args[1] + "\" run";
        if (args[3] != "-") command += " --business-ingress \"" + args[3] + "\"";
        var info = new ProcessStartInfo(args[0], command);
        info.UseShellExecute = false;
        info.RedirectStandardOutput = true;
        info.RedirectStandardError = true;
        using (var child = Process.Start(info)) {
            File.WriteAllText(args[2] + ".pid", child.Id.ToString());
            var output = child.StandardOutput.ReadToEndAsync();
            var errors = child.StandardError.ReadToEndAsync();
            SetConsoleCtrlHandler(IntPtr.Zero, true);
            if (args.Length > 6) {
                var deadline = Stopwatch.StartNew();
                int maximum = int.Parse(args[4]);
                int poll = int.Parse(args[6]);
                if (maximum <= 0 || poll <= 0) throw new ArgumentException("positive fixture timing required");
                while (deadline.ElapsedMilliseconds < maximum && !File.Exists(args[5]) && !child.HasExited) {
                    long remaining = maximum - deadline.ElapsedMilliseconds;
                    if (remaining <= 0) break;
                    Thread.Sleep((int)Math.Min(poll, remaining));
                }
            } else {
                Thread.Sleep(int.Parse(args[4]));
            }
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
