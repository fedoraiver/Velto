using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows.Forms;

internal static class VeltoOpenPack
{
    private static readonly UTF8Encoding Utf8 = new UTF8Encoding(false);

    [STAThread]
    private static int Main(string[] args)
    {
        try
        {
            if (args.Length != 1)
                throw new ArgumentException("Select one Velto project pack to open.");

            var deployment = Directory.GetParent(AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\'));
            var engine = Path.Combine(deployment.FullName, "use", "velto-engine.exe");
            Open(engine, args[0]);
            return 0;
        }
        catch (Exception error)
        {
            MessageBox.Show(error.Message, "Velto project pack", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }

    internal static string Request(string project)
    {
        // Require a fully qualified drive or UNC path. The Manager owns canonicalization.
        var drive = project.Length >= 3 && Char.IsLetter(project[0]) && project[1] == ':' && project[2] == '\\';
        var unc = project.StartsWith(@"\\", StringComparison.Ordinal) &&
            !project.StartsWith(@"\\.\", StringComparison.Ordinal);
        if ((!drive && !unc) || !project.EndsWith(".veltopack", StringComparison.OrdinalIgnoreCase))
            throw new ArgumentException("Expected an absolute path to a .veltopack file.");

        return new JavaScriptSerializer().Serialize(new { op = "open_session", project, desktop = true });
    }

    internal static ProcessStartInfo ManagerStartInfo(string engine)
    {
        return new ProcessStartInfo(engine, "--manage")
        {
            WorkingDirectory = Path.GetDirectoryName(engine),
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardInput = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            StandardOutputEncoding = Utf8,
            StandardErrorEncoding = Utf8,
        };
    }

    internal static void Open(string engine, string project)
    {
        var request = Request(project);
        if (!File.Exists(engine))
            throw new FileNotFoundException("Velto is missing at " + engine + ". Deploy Velto and retry.");

        // The Framework uses Console.InputEncoding for the pipe writer. Its BOM-free
        // Unicode setting works without a console. Write UTF-8 to the underlying stream.
        Console.InputEncoding = new UnicodeEncoding(false, false);
        using (var process = Process.Start(ManagerStartInfo(engine)))
        {
            Task<string> reply = process.StandardOutput.ReadLineAsync();
            Task<string> diagnostics = process.StandardError.ReadToEndAsync();
            Task send = Task.Run(() =>
            {
                try
                {
                    var bytes = Utf8.GetBytes(request + "\n");
                    using (var input = process.StandardInput)
                        input.BaseStream.Write(bytes, 0, bytes.Length);
                }
                catch (IOException)
                {
                    // A client that rejected startup may have already closed its input pipe.
                }
            });

            if (!Task.WhenAll(send, reply).Wait(TimeSpan.FromSeconds(60)))
                throw new TimeoutException("Velto Manager did not respond within 60 seconds. Check whether the project opened before retrying.");

            if (String.IsNullOrWhiteSpace(reply.Result))
            {
                var detail = diagnostics.Wait(250) ? diagnostics.Result.Trim() : "";
                throw new InvalidOperationException("Velto Manager returned no reply. Deploy a build that supports --manage. " + detail);
            }

            CheckReply(reply.Result);
        }
    }

    internal static void CheckReply(string line)
    {
        Dictionary<string, object> reply;
        try
        {
            reply = new JavaScriptSerializer().Deserialize<Dictionary<string, object>>(line);
        }
        catch (ArgumentException)
        {
            throw new InvalidOperationException("Velto Manager returned an invalid reply. Deploy a build that supports --manage.");
        }

        object ok, result, error, code;
        if (reply != null && reply.TryGetValue("ok", out ok) && ok is bool)
        {
            if ((bool)ok && reply.TryGetValue("result", out result) && result is Dictionary<string, object>)
                return;
            if (!(bool)ok && reply.TryGetValue("error", out error) && error is string)
            {
                var suffix = reply.TryGetValue("code", out code) && code is string ? " (" + code + ")" : "";
                throw new InvalidOperationException("Velto Manager could not open the project pack" + suffix + ".\n" + error);
            }
        }
        throw new InvalidOperationException("Velto Manager returned an invalid reply. Deploy a build that supports --manage.");
    }
}
