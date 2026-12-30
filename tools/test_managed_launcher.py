"""Exercise Start-Velto.ps1 with a simulated workspace and native commands."""

from hashlib import sha256
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


TOOLS = Path(__file__).resolve().parent
SKETCH = Path("assets/templates/Sketch.veltopack")
BUILD = {"id": "mock-build", "commit": "mock-commit", "built_at": "2026-12-29T00:00:00Z"}
PROGRAMS = ("velto-engine", "velto-gui", "velto-cli", "velto-manager")

NATIVE_STUB = r"""
using System;
using System.IO;
using System.Reflection;
using System.Text;
using System.Web.Script.Serialization;

class Stub
{
    static int Main(string[] args)
    {
        string root = Environment.GetEnvironmentVariable("VELTO_MANAGED_LAUNCH_FIXTURE");
        string exe = Assembly.GetExecutingAssembly().Location;
        string name = Path.GetFileNameWithoutExtension(exe);
        var utf8 = new UTF8Encoding(false, true);
        var output = new StreamWriter(Console.OpenStandardOutput(), utf8) { AutoFlush = true };
        bool request = name == "velto-manager" && args.Length == 1 && args[0] == "--request";
        string input = null;
        if (request)
        {
            using (var reader = new StreamReader(Console.OpenStandardInput(), utf8, false))
                input = reader.ReadToEnd();
        }
        var call = new JavaScriptSerializer().Serialize(new { exe, args, input });
        File.AppendAllText(Path.Combine(root, "calls.jsonl"), call + "\n", utf8);

        if (name == "cargo")
        {
            output.Write(File.ReadAllText(Path.Combine(root, "cargo.jsonl")));
            return 0;
        }
        if (args.Length == 1 && args[0] == "--build-info")
        {
            output.WriteLine(File.ReadAllText(Path.Combine(root, name + ".json")));
            return 0;
        }
        if (request)
        {
            output.Write(File.ReadAllText(Path.Combine(root, "reply"), utf8));
            return int.Parse(File.ReadAllText(Path.Combine(root, "exit-code")));
        }
        Console.Error.WriteLine("Unexpected simulated Velto command.");
        return 99;
    }
}
"""

DRIVER = r"""
$ErrorActionPreference = 'Stop'
$root = $env:VELTO_MANAGED_LAUNCH_FIXTURE
function Start-Process { throw 'Unexpected process launch in the simulated session.' }
$fixture = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText((Join-Path $root 'args.json')))
# Apply malformed test values only after PowerShell has started in the sandbox.
$env:LOCALAPPDATA = $fixture.local_data
$arguments = @{}
foreach ($property in $fixture.arguments.PSObject.Properties) { $arguments[$property.Name] = $property.Value }
try {
    & (Join-Path $root 'tools\Start-Velto.ps1') @arguments
} catch {
    [Console]::Error.WriteLine($_.ToString())
    exit 1
}
"""

DESKTOP_SESSION = r"""
function Get-VeltoPortState {
    param($Port)
    [pscustomobject]@{ Kind = 'Velto'; EngineId = 123; Port = $Port }
}
function Assert-VeltoPortState {
    param($State, $Port, $BuildId)
    if ($BuildId -cne 'mock-build' -or $State.Port -ne $Port) { throw 'Invalid desktop port check.' }
}
function Invoke-VeltoDesktopReopen {
    param($Engine, $EngineArgs, $Port, $EngineId)
    $call = @{ engine = $Engine; args = $EngineArgs; port = $Port; engine_id = $EngineId }
    [IO.File]::WriteAllText((Join-Path $env:VELTO_MANAGED_LAUNCH_FIXTURE 'reopen.json'),
        (ConvertTo-Json -InputObject $call -Compress))
}
"""


class SketchTemplateTests(unittest.TestCase):
    def test_template_contains_only_the_original_sketch(self):
        package = (TOOLS.parent / SKETCH).read_bytes()
        self.assertEqual(package[:8], b"VELTOPK\0")
        end = 12 + int.from_bytes(package[8:12], "little")
        source = package[end:-32]
        self.assertEqual(json.loads(package[12:end]), {
            "version": 1, "media_mode": "copy",
            "files": [{"path": "project.velto", "bytes": len(source)}],
        })
        # SHA-256 of git show 5bbf961:examples/Sketch.velto, independent of local edits.
        self.assertEqual(sha256(source).hexdigest(),
                         "02d823ac136761e5fd9537b43167458e2330f38f54e2199e94fcb05d1bff936d")
        self.assertEqual(package[-32:], sha256(package[:end] + sha256(source).digest()).digest())


@unittest.skipUnless(os.name == "nt", "the launcher requires Windows")
class ManagedLauncherTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        system = Path(os.environ["SystemRoot"])
        cls.powershell = os.environ.get("VELTO_TEST_POWERSHELL") or str(
            system / "System32/WindowsPowerShell/v1.0/powershell.exe"
        )
        compiler = system / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
        if not shutil.which(cls.powershell) or not compiler.is_file():
            raise unittest.SkipTest("PowerShell and the x64 .NET Framework C# compiler are required")
        temp = tempfile.TemporaryDirectory(prefix="velto managed stub ")
        cls.addClassCleanup(temp.cleanup)
        source = Path(temp.name) / "stub.cs"
        cls.stub = source.with_suffix(".exe")
        source.write_text(NATIVE_STUB, encoding="ascii")
        result = subprocess.run(
            [str(compiler), "/nologo", "/target:exe", "/reference:System.Web.Extensions.dll",
             f"/out:{cls.stub}", str(source)],
            cwd=temp.name, capture_output=True, text=True, timeout=30,
            creationflags=subprocess.CREATE_NO_WINDOW,
        )
        if result.returncode:
            raise RuntimeError(result.stdout + result.stderr)

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="velto managed launch ")
        self.addCleanup(temp.cleanup)
        sandbox = Path(temp.name).resolve()
        self.root = sandbox / "Velto"
        self.local_data = sandbox / "Local AppData [test]"
        self.sketch = self.local_data / "Velto" / "Projects" / "Sketch.veltopack"
        self.workspace = self.sketch.with_suffix(".veltopack.workspace")
        self.legacy = self.root / "examples" / "Sketch.veltopack"
        self.caller = self.root / "caller with spaces"
        self.commands = self.root / "mock commands"
        self.artifacts = self.root / "target" / "debug"
        self.deployed = self.root / "target" / "use"
        scripts = self.root / "tools"
        for path in (self.caller, self.commands, self.artifacts, scripts):
            path.mkdir(parents=True)
        for name in ("Start-Velto.ps1", "Velto-Build.ps1", "Velto-Deploy.ps1"):
            shutil.copy2(TOOLS / name, scripts)
        (scripts / "Velto-Bridge.ps1").write_text(
            "function Install-VeltoBridge { param($Root, $Destination)\n"
            "    [pscustomobject]@{ Available = $false; Reason = 'Simulation' }\n}\n",
            encoding="ascii",
        )
        (scripts / "Velto-Session.ps1").write_text(DESKTOP_SESSION, encoding="ascii")
        (self.root / "driver.ps1").write_text(DRIVER, encoding="ascii")
        shutil.copy2(self.stub, self.commands / "cargo.exe")
        events = []
        for name in PROGRAMS:
            exe = self.artifacts / f"{name}.exe"
            shutil.copy2(self.stub, exe)
            self.write_json(f"{name}.json", BUILD)
            events.append({"reason": "compiler-artifact", "target": {"name": name, "kind": ["bin"]},
                           "executable": str(exe)})
        events.append({"reason": "build-finished", "success": True})
        (self.root / "cargo.jsonl").write_text("\n".join(map(json.dumps, events)) + "\n",
                                             encoding="ascii")
        self.package = self.caller / "song \u96ea [demo].VELTOPACK"
        self.package.touch()
        self.reply({"ok": True, "result": {"session_id": "test-session", "project": str(self.package),
                                          "port": 49160, "pid": 123, "build": BUILD, "desktop": True}})

    def write_json(self, name, value):
        (self.root / name).write_text(json.dumps(value), encoding="ascii")

    def reply(self, response, exit_code=0):
        (self.root / "reply").write_text(json.dumps(response) + "\n", encoding="ascii")
        (self.root / "exit-code").write_text(str(exit_code), encoding="ascii")

    def install_template(self):
        template = self.root / SKETCH
        template.parent.mkdir(parents=True)
        shutil.copyfile(TOOLS.parent / SKETCH, template)
        return template

    def launch(self, *, local_data=None, **arguments):
        self.write_json("args.json", {"arguments": arguments,
                                     "local_data": str(self.local_data if local_data is None else local_data)})
        (self.root / "calls.jsonl").unlink(missing_ok=True)
        env = dict(os.environ, PATH=str(self.commands), VELTO_MANAGED_LAUNCH_FIXTURE=str(self.root),
                   LOCALAPPDATA=str(self.local_data), APPDATA=str(self.root.parent / "Roaming"),
                   USERPROFILE=str(self.root.parent),
                   CARGO_TARGET_DIR=str(self.artifacts.parent),
                   CARGO_BUILD_BUILD_DIR=str(self.root / "isolated build"))
        return subprocess.run(
            [self.powershell, "-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy",
             "Bypass", "-File", str(self.root / "driver.ps1")],
            cwd=self.caller, env=env, capture_output=True, text=True, errors="replace",
            timeout=30, creationflags=subprocess.CREATE_NO_WINDOW,
        )

    def calls(self):
        path = self.root / "calls.jsonl"
        return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()] if path.exists() else []

    def assert_open(self, calls, request):
        opens = [call for call in calls if call["args"] == ["--request"]]
        self.assertEqual(len(opens), 1, calls)
        self.assertEqual(opens[0], calls[-1])
        self.assertEqual(Path(opens[0]["exe"]), self.deployed / "velto-manager.exe")
        lines = opens[0]["input"].splitlines()
        self.assertEqual(len(lines), 1, lines)
        self.assertEqual(json.loads(lines[0]), {"op": "open_session", "desktop": True, **request})
        self.assertFalse((self.root / "reopen.json").exists())

    def assert_reuse_checks(self, calls):
        self.assertEqual([(Path(call["exe"]), call["args"]) for call in calls[:-1]],
                         [(self.deployed / f"{name}.exe", ["--build-info"]) for name in PROGRAMS])

    def test_default_launch_installs_only_the_bundled_sketch(self):
        template = self.install_template()
        self.legacy.parent.mkdir()
        editable = self.legacy.with_suffix(".velto")
        editable.write_bytes(b"local edits")
        pool = self.legacy.parent / ".velto-resources"
        pool.mkdir()
        (pool / "local.blob").write_bytes(b"private")
        result = self.launch()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assert_open(self.calls(), {"project": str(self.sketch)})
        self.assertEqual(self.sketch.read_bytes(), template.read_bytes())
        self.assertEqual(editable.read_bytes(), b"local edits")
        self.assertEqual((pool / "local.blob").read_bytes(), b"private")
        self.assertCountEqual(self.legacy.parent.iterdir(), [editable, pool])
        self.assertCountEqual(self.sketch.parent.iterdir(), [self.sketch])

    def test_default_launch_ignores_checkout_package_and_workspace(self):
        template = self.install_template()
        recovery = self.legacy.with_suffix(".veltopack.workspace") / "files" / "project.velto"
        recovery.parent.mkdir(parents=True)
        recovery.write_bytes(b"unsaved work")
        self.legacy.write_bytes(b"existing checkout package")
        result = self.launch()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assert_open(self.calls(), {"project": str(self.sketch)})
        self.assertEqual(self.sketch.read_bytes(), template.read_bytes())
        self.assertEqual(self.legacy.read_bytes(), b"existing checkout package")
        self.assertEqual(recovery.read_bytes(), b"unsaved work")

    def test_orphaned_workspace_blocks_default_creation(self):
        self.install_template()
        self.workspace.mkdir(parents=True)
        recovery = self.workspace / "unsaved"
        recovery.write_bytes(b"recover me")
        result = self.launch()
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("Sketch.veltopack.workspace", result.stderr)
        self.assertIn("recovery", result.stderr)
        self.assertNotIn(["--request"], [call["args"] for call in self.calls()])
        self.assertCountEqual(self.sketch.parent.iterdir(), [self.workspace])
        self.assertEqual(recovery.read_bytes(), b"recover me")
        self.assertFalse(self.legacy.parent.exists())

    def test_default_launch_rejects_unsafe_local_app_data(self):
        self.install_template()
        for path in ("", "   ", "relative", self.root.drive + "relative", str(self.root)[2:],
                     self.root, self.root.parent, self.root / "escape" / "..",
                     self.local_data / "old.veltopack.workspace" / "files"):
            with self.subTest(path=path):
                result = self.launch(local_data=path)
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn("LOCALAPPDATA", result.stderr)
                self.assertNotIn(["--request"], [call["args"] for call in self.calls()])
                self.assertFalse(self.legacy.parent.exists())
                self.assertFalse(self.sketch.exists())
                self.assertFalse(any(self.root.rglob("Projects")))

    def test_default_launch_rejects_redirected_parent(self):
        import _winapi

        self.install_template()
        self.local_data.mkdir()
        _winapi.CreateJunction(str(self.root), str(self.local_data / "Velto"))
        result = self.launch()
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("reparse point", result.stderr)
        self.assertNotIn(["--request"], [call["args"] for call in self.calls()])
        self.assertFalse((self.root / "Projects").exists())

    def test_default_launch_preserves_local_package_without_template(self):
        self.workspace.mkdir(parents=True)
        self.sketch.write_bytes(b"local package")
        result = self.launch()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assert_open(self.calls(), {"project": str(self.sketch)})
        self.reply({"ok": False, "code": "open_failed", "error": "Cannot open package."}, 1)
        result = self.launch(UseExisting=True)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("open_failed", result.stderr)
        calls = self.calls()
        self.assert_reuse_checks(calls)
        self.assert_open(calls, {"project": str(self.sketch)})
        self.assertEqual(self.sketch.read_bytes(), b"local package")

    def test_default_creation_requires_verified_build_and_intact_template(self):
        template = self.install_template()
        result = self.launch(UseExisting=True)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("Missing or damaged Velto deployment", result.stderr)
        self.assertFalse(self.sketch.parent.exists())
        template.write_bytes(b"damaged")
        result = self.launch()
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("bundled Sketch package is damaged", result.stderr)
        self.assertNotIn(["--request"], [call["args"] for call in self.calls()])
        self.assertFalse(self.sketch.parent.exists())
        shutil.copyfile(TOOLS.parent / SKETCH, template)
        result = self.launch(UseExisting=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assert_open(self.calls(), {"project": str(self.sketch)})
        self.assertEqual(self.sketch.read_bytes(), template.read_bytes())

    def test_explicit_missing_package_is_never_seeded(self):
        self.install_template()
        result = self.launch(Project=str(self.sketch))
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertEqual(self.calls(), [])
        self.assertFalse(self.sketch.parent.exists())

    def test_rejects_text_projects_before_any_launch(self):
        source = self.caller / "project.velto"
        source.write_bytes(b"internal source")
        for options in ({}, {"Managed": True}, {"Port": 48216}, {"Create": True}):
            with self.subTest(options=options):
                result = self.launch(Project=source.name, **options)
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn(".veltopack", result.stderr)
                self.assertEqual(self.calls(), [])
        self.assertEqual(source.read_bytes(), b"internal source")

    def test_create_delegates_new_package_to_manager(self):
        self.install_template()
        target = self.caller / "new \u96ea [song].veltopack"
        result = self.launch(Project=target.name, Create=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assert_open(self.calls(), {"project": str(target), "create": True})
        self.assertFalse(target.exists(), "Only the manager may create the package")
        self.assertFalse(self.sketch.parent.exists())

    def test_create_requires_an_unused_explicit_managed_path(self):
        self.package.write_bytes(b"existing package")
        for options in ({}, {"Project": self.package.name}, {"Project": "new.veltopack", "Port": 48216}):
            with self.subTest(options=options):
                result = self.launch(Create=True, **options)
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertEqual(self.calls(), [])
        self.assertEqual(self.package.read_bytes(), b"existing package")
        self.assertFalse(self.sketch.parent.exists())

    def test_managed_launch_uses_verified_deployment_and_resolves_options(self):
        media = [self.caller / "takes [a]", self.caller / "media \u96ea"]
        for path in media:
            path.mkdir()
        settings = "new settings \u96ea.json"
        result = self.launch(Project=self.package.name, Managed=True, Settings=settings,
                             MediaDir=[path.name for path in media])
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("Velto session test-session is listening on port 49160.", result.stdout)
        calls = self.calls()
        self.assertEqual(Path(calls[0]["exe"]), self.commands / "cargo.exe")
        self.assertTrue(any(call["args"] == ["--build-info"] for call in calls))
        self.assert_open(calls, {"project": str(self.package), "settings": str(self.caller / settings),
                                 "media_dirs": list(map(str, media))})

    def test_package_selects_managed_launch_and_can_reuse_deployment(self):
        result = self.launch(Project=self.package.name, local_data="")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assert_open(self.calls(), {"project": str(self.package)})
        result = self.launch(Project=self.package.name, UseExisting=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        calls = self.calls()
        self.assert_reuse_checks(calls)
        self.assert_open(calls, {"project": str(self.package)})
        self.assertFalse(self.sketch.parent.exists())
        self.assertFalse(self.legacy.parent.exists())

    def test_explicit_managed_rejects_desktop_options_before_build_or_launch(self):
        result = self.launch(Project=self.package.name, Managed=True, Port=47351, Actions="actions.json",
                             MidiPorts=True, AllowAudioInput=True, AllowAudioRecording=True,
                             Vst2Dir=["vst2"], Vst3Dir=["vst3"], ClapDir=["clap"])
        self.assertNotEqual(result.returncode, 0, result.stdout)
        for option in ("Port", "Actions", "MidiPorts", "AllowAudioInput", "AllowAudioRecording",
                       "Vst2Dir", "Vst3Dir", "ClapDir"):
            self.assertIn(f"-{option}", result.stderr)
        self.assertEqual(self.calls(), [])

    def test_failed_build_verification_never_calls_manager(self):
        for name in ("velto-gui", "velto-manager"):
            with self.subTest(name=name):
                self.write_json(f"{name}.json", dict(BUILD, id="wrong-build"))
                result = self.launch(Project=self.package.name)
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn("Velto build mismatch", result.stderr)
                self.assertNotIn(["--request"], [call["args"] for call in self.calls()])
                self.write_json(f"{name}.json", BUILD)

    def test_manager_failure_is_reported_without_desktop_fallback(self):
        self.reply({"ok": False, "code": "permissions_mismatch", "error": "Media directories differ."}, 1)
        result = self.launch(Project=self.package.name)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("permissions_mismatch", result.stderr)
        self.assertIn("Media directories differ.", result.stderr)
        self.assert_open(self.calls(), {"project": str(self.package)})

    def test_package_reopens_at_the_requested_port(self):
        self.install_template()
        result = self.launch(Project=self.package.name, Port=48216)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertFalse(self.sketch.parent.exists())
        self.assertFalse(self.legacy.parent.exists())
        self.assertNotIn(["--request"], [call["args"] for call in self.calls()])
        reopen = json.loads((self.root / "reopen.json").read_text(encoding="utf-8"))
        self.assertEqual(reopen, {"engine": str(self.deployed / "velto-engine.exe"),
                                  "engine_id": 123, "port": 48216,
                                  "args": [f'"{self.package}"', "--port", "48216", "--desktop"]})

    def test_desktop_option_alone_uses_the_bundled_sketch(self):
        template = self.install_template()
        (self.caller / "actions.json").touch()
        result = self.launch(Actions="actions.json")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertNotIn(["--request"], [call["args"] for call in self.calls()])
        self.assertEqual(self.sketch.read_bytes(), template.read_bytes())
        self.assertFalse(self.legacy.parent.exists())
        reopen = json.loads((self.root / "reopen.json").read_text(encoding="utf-8"))
        self.assertEqual(reopen["args"], [f'"{self.sketch}"', "--port", "47351", "--desktop",
                                         "--actions", f'"{self.caller / "actions.json"}"'])


if __name__ == "__main__":
    unittest.main()
