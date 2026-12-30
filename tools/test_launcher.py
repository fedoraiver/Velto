"""Exercise the Windows launcher with native stubs and Cargo JSON fixtures.

Run with `python -m unittest discover -s tools -p test_launcher.py -v`.
"""

import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import threading
import unittest


TOOLS = Path(__file__).resolve().parent
PROGRAMS = {"Engine": "velto-engine", "Gui": "velto-gui", "Cli": "velto-cli",
            "Manager": "velto-manager"}
CARGO_PACKAGES = {"Engine": ("engine", "velto-engine"), "Gui": ("ui", "velto-ui"),
                  "Cli": ("cli", "velto"), "Manager": ("manager", "velto-manager")}
BRIDGE_FILES = ("velto_vst3.dll", "VST3-SDK-LICENSE.txt")
MIDI_INPUT = "midi:in:" + "a" * 64
MIDI_OTHER_INPUT = "midi:in:" + "b" * 64
MIDI_OUTPUT = "midi:out:" + "c" * 64
# U10 added customizable tool cursors at this commit. These identities model a
# build at that commit and one at its parent.
CURSOR_BUILD = {
    "id": "cursor-build",
    "commit": "c6153bfd7ff83998137fb188ea129110356034ff",
    "built_at": "2026-12-28T11:50:36Z",
}
STALE_BUILD = {
    "id": "before-cursor-build",
    "commit": "37450538708166be5af0583e0013d48eb817c6a4",
    "built_at": "2026-12-28T11:32:39Z",
}

MOCK_SOURCE = r"""
using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Web.Script.Serialization;

class LauncherStub
{
    static int Main(string[] args)
    {
        string exe = Process.GetCurrentProcess().MainModule.FileName;
        string name = Path.GetFileNameWithoutExtension(exe);
        string fixture = Environment.GetEnvironmentVariable("VELTO_TEST_FIXTURE");
        string log = Path.Combine(fixture, "calls", Guid.NewGuid() + ".json");
        File.WriteAllText(log, new JavaScriptSerializer().Serialize(new { exe, args }));

        if (name == "cargo")
        {
            Console.Write(File.ReadAllText(Path.Combine(fixture, "cargo.jsonl")));
            return int.Parse(File.ReadAllText(Path.Combine(fixture, "cargo-exit")));
        }
        if (args.Length == 1 && args[0] == "--build-info")
        {
            // The identity travels with the executable, even in a staging directory.
            string info = Path.Combine(fixture, "build-info", "BUILD_ID", name + ".exe.json");
            Console.WriteLine(File.ReadAllText(info));
            return 0;
        }
        if (name == "velto-engine" && args.Length == 1 && args[0] == "--list-midi-ports")
        {
            string ports = Path.Combine(fixture, "midi-ports.json");
            if (!File.Exists(ports))
                return 1;
            Console.WriteLine(File.ReadAllText(ports));
            return 0;
        }
        if (name == "velto-gui" && Array.IndexOf(args, "--editor-bindings") >= 0)
        {
            // A private-pipe desktop stand-in without an actual window or graphics context.
            string pending = Path.Combine(fixture, "desktop-" + Process.GetCurrentProcess().Id);
            File.WriteAllText(pending, "");
            Stopwatch timeout = Stopwatch.StartNew();
            while (!File.Exists(pending + ".close") && !File.Exists(Path.Combine(fixture, "done"))
                    && timeout.ElapsedMilliseconds < 120000)
                Thread.Sleep(25);
            File.WriteAllText(pending + ".closed", "");
            return 0;
        }
        string ready = Path.Combine(fixture, "readiness-receipt");
        if (name == "velto-engine" && Array.IndexOf(args, "--desktop") >= 0)
        {
            // Stay alive across the launcher's readiness check.
            Stopwatch timeout = Stopwatch.StartNew();
            while (!File.Exists(ready) && timeout.ElapsedMilliseconds < 5000)
                Thread.Sleep(20);
            Thread.Sleep(500);
            return File.Exists(ready) ? 0 : 1;
        }
        Console.Error.WriteLine("Unexpected invocation of " + exe);
        return 2;
    }
}
"""

BRIDGE = r"""
function Install-VeltoBridge {
    param([string] $Root, [string] $Destination)
    if ($Root -ne $env:VELTO_TEST_FIXTURE -or
        $Destination -ne (Join-Path $env:CARGO_TARGET_DIR 'debug')) {
        throw 'Unexpected bridge installation directory.'
    }
    $source = Join-Path $Root 'mock bridge'
    if (!(Test-Path -LiteralPath $source)) {
        return [pscustomobject]@{ Available = $false; Files = [string[]]@(); Reason = 'No SDK' }
    }
    $files = foreach ($name in 'velto_vst3.dll', 'VST3-SDK-LICENSE.txt') {
        $path = Join-Path $Destination $name
        Copy-Item -LiteralPath (Join-Path $source $name) -Destination $path
        $path
    }
    # Simulate another build replacing a verified artifact before staging.
    if (Test-Path -LiteralPath (Join-Path $Root 'replace-ui')) {
        Copy-Item -LiteralPath (Join-Path $Root 'target\debug\velto-gui.exe') -Destination $Destination
    }
    [pscustomobject]@{ Available = $true; Files = [string[]]$files; Reason = '' }
}
"""

DRIVER = r"""
param([string] $Mode)
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion.Major -ne 5 -or $PSVersionTable.PSVersion.Minor -ne 1) {
    throw 'This test requires Windows PowerShell 5.1.'
}
$root = $env:VELTO_TEST_FIXTURE
try {
    if ($Mode -eq 'probe') {
        . (Join-Path $root 'tools\Velto-Session.ps1')
        $port = [int](Get-Content -LiteralPath (Join-Path $root 'port'))
        $state = Get-VeltoPortState -Port $port
        "VELTO_TEST_KIND $($state.Kind)"
        Assert-VeltoPortState -State $state -Port $port -BuildId 'current'
    } elseif ($Mode -eq 'launch') {
        function Read-Host {
            param([string] $Prompt)
            if ($Prompt -notlike 'Allow port numbers for this run,*') {
                throw "Unexpected launcher prompt: $Prompt"
            }
            [IO.File]::ReadAllText((Join-Path $root 'midi-choice'))
        }
        $values = Get-Content -LiteralPath (Join-Path $root 'arguments.json') -Raw |
            ConvertFrom-Json
        $arguments = @{}
        foreach ($property in $values.PSObject.Properties) {
            $arguments[$property.Name] = $property.Value
        }
        & (Join-Path $root 'tools\Start-Velto.ps1') @arguments
    } else {
        . (Join-Path $root 'tools\Velto-Build.ps1')
        $result = switch ($Mode) {
            'resolve' { Resolve-VeltoBuild -Root $root }
            'deploy' { Resolve-VeltoLaunch -Root $root }
            'reuse' { Resolve-VeltoLaunch -Root $root -UseExisting }
            default { throw "Unexpected test mode $Mode" }
        }
        'VELTO_TEST_RESULT ' + (ConvertTo-Json -InputObject $result -Depth 5 -Compress)
    }
} catch {
    [Console]::Error.WriteLine($_.ToString())
    exit 1
}
"""


def write_json(path, value):
    path.write_text(json.dumps(value), encoding="ascii")


@unittest.skipUnless(os.name == "nt", "the launcher requires Windows PowerShell 5.1")
class WindowsFixture(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        system = Path(os.environ["SystemRoot"])
        cls.powershell = system / "System32/WindowsPowerShell/v1.0/powershell.exe"
        if not cls.powershell.is_file():
            raise unittest.SkipTest("Windows PowerShell 5.1 is unavailable")
        compiler = system / "Microsoft.NET/Framework/v4.0.30319/csc.exe"
        if not compiler.is_file():
            raise unittest.SkipTest("the Windows .NET Framework C# compiler is unavailable")
        if not (TOOLS / "Velto-Build.ps1").is_file():
            raise RuntimeError("tools/Velto-Build.ps1 is required.")
        temp = tempfile.TemporaryDirectory(prefix="velto launcher stub ")
        cls.addClassCleanup(temp.cleanup)
        cls.stubs = {}
        for build in (STALE_BUILD, CURSOR_BUILD):
            source = Path(temp.name) / (build["id"] + ".cs")
            stub = source.with_suffix(".exe")
            source.write_text(MOCK_SOURCE.replace("BUILD_ID", build["id"]), encoding="ascii")
            result = subprocess.run(
                [str(compiler), "/nologo", "/target:exe", "/reference:System.Web.Extensions.dll",
                 f"/out:{stub}", str(source)],
                cwd=temp.name, capture_output=True, text=True, timeout=30,
                creationflags=subprocess.CREATE_NO_WINDOW,
            )
            if result.returncode:
                raise RuntimeError(result.stdout + result.stderr)
            cls.stubs[build["id"]] = stub

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="velto launcher fixture ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.caller = self.root / "caller with spaces"
        self.stale = self.root / "target/debug"
        self.use = self.root / "target/use"
        self.selected = self.root / "isolated target/debug"
        self.cargo = self.root / "mock commands/cargo.exe"
        self.calls_dir = self.root / "calls"
        for path in (self.caller, self.stale, self.selected, self.cargo.parent,
                     self.calls_dir, self.root / "tools"):
            path.mkdir(parents=True)
        shutil.copy2(TOOLS / "Start-Velto.ps1", self.root / "tools")
        for helper in TOOLS.glob("Velto-*.ps1"):
            if helper.name != "Velto-Bridge.ps1":
                shutil.copy2(helper, self.root / "tools")
        (self.root / "tools/Velto-Bridge.ps1").write_text(BRIDGE, encoding="ascii")
        (self.root / "Cargo.toml").write_text("[workspace]\n", encoding="ascii")
        for field, (member, package) in CARGO_PACKAGES.items():
            source = self.root / member
            (source / "src").mkdir(parents=True)
            (source / "src/main.rs").touch()
            (source / "Cargo.toml").write_text(
                f'[package]\nname = "{package}"\nversion = "0.1.0"\n'
                f'[[bin]]\nname = "{PROGRAMS[field]}"\npath = "src/main.rs"\n', encoding="ascii",
            )
        (self.root / "driver.ps1").write_text(DRIVER, encoding="ascii")
        shutil.copy2(self.stubs[CURSOR_BUILD["id"]], self.cargo)
        self.install(self.stale, STALE_BUILD)
        self.install(self.selected, CURSOR_BUILD)
        self.artifacts()

    def install(self, directory, metadata):
        info = self.root / "build-info" / metadata["id"]
        info.mkdir(parents=True, exist_ok=True)
        for name in PROGRAMS.values():
            exe = directory / f"{name}.exe"
            shutil.copy2(self.stubs[metadata["id"]], exe)
            write_json(info / (exe.name + ".json"), metadata)

    def artifacts(self, fresh=False, exit_code=0):
        artifacts = [{
            "reason": "compiler-artifact",
            "target": {"name": "velto_protocol", "kind": ["lib"]},
            "executable": None,
            "fresh": fresh,
        }]
        for field, name in PROGRAMS.items():
            exe = self.selected / f"{name}.exe"
            member, package = CARGO_PACKAGES[field]
            source = self.root / member
            artifacts.append({
                "reason": "compiler-artifact",
                "package_id": f"path+{source.as_uri()}#{package}@0.1.0",
                "manifest_path": str(source / "Cargo.toml"),
                "target": {"name": name, "kind": ["bin"], "crate_types": ["bin"],
                           "src_path": str(source / "src/main.rs")},
                "profile": {"test": False},
                "filenames": [str(exe)],
                "executable": str(exe),
                "fresh": fresh,
            })
        artifacts.append({"reason": "build-finished", "success": exit_code == 0})
        (self.root / "cargo.jsonl").write_text(
            "".join(json.dumps(item) + "\n" for item in artifacts), encoding="ascii",
        )
        (self.root / "cargo-exit").write_text(str(exit_code), encoding="ascii")

    def run_powershell(self, mode):
        # The only Cargo on PATH is the fixture executable. All Velto binaries
        # and all paths given to the launcher are inside this temp directory.
        env = dict(os.environ, PATH=str(self.cargo.parent),
                   VELTO_TEST_FIXTURE=str(self.root),
                   CARGO_TARGET_DIR=str(self.selected.parent),
                   CARGO_BUILD_BUILD_DIR=str(self.root / "isolated build"))
        return subprocess.run(
            [str(self.powershell), "-NoLogo", "-NoProfile", "-NonInteractive",
             "-ExecutionPolicy", "Bypass", "-File", str(self.root / "driver.ps1"), mode],
            cwd=self.caller, env=env, capture_output=True, text=True, errors="replace",
            # Deployment checks all four binaries both before and after copying.
            timeout=90, creationflags=subprocess.CREATE_NO_WINDOW,
        )

    def calls(self):
        return [(Path(row["exe"]), row["args"]) for row in
                (json.loads(path.read_text(encoding="utf-8"))
                 for path in self.calls_dir.glob("*.json"))]

    def cargo_calls(self, count):
        calls = [args for exe, args in self.calls() if exe == self.cargo]
        self.assertEqual(len(calls), count, self.calls())
        for args in calls:
            self.assertEqual(args[0], "build")
            self.assertIn("--workspace", args)
            self.assertIn("--locked", args)
            message_formats = [arg.partition("=")[2] for arg in args
                               if arg.startswith("--message-format=")]
            message_formats += [value for flag, value in zip(args, args[1:])
                                if flag == "--message-format"]
            self.assertTrue(any(value.startswith("json") for value in message_formats), args)

    def resolve(self, mode="resolve", expected_build=CURSOR_BUILD):
        result = self.run_powershell(mode)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        prefix = "VELTO_TEST_RESULT "
        rows = [line[len(prefix):] for line in result.stdout.splitlines()
                if line.startswith(prefix)]
        self.assertEqual(len(rows), 1, result.stdout)
        resolved = json.loads(rows[0])
        directory = self.selected if mode == "resolve" else self.use
        for field, name in PROGRAMS.items():
            self.assertEqual(Path(resolved[field]), directory / f"{name}.exe")
        for key, expected in expected_build.items():
            self.assertEqual(resolved["Build"][key], expected)
        return resolved

    def assert_only_selected_binaries_were_used(self):
        self.assertFalse([exe for exe, _ in self.calls()
                          if exe != self.cargo and exe.parent != self.selected], self.calls())


class LauncherTests(WindowsFixture):
    def test_port_probe_rejects_legacy_other_and_mismatched_services(self):
        # Only this loopback listener receives the probe. Never send project paths or credentials.
        status = dict(can_redo=False, playing=False, looping=False, can_undo=False, beat=0)
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            listener.settimeout(25)
            write_json(self.root / "port", listener.getsockname()[1])

            def reply(message, observed):
                with listener.accept()[0] as conn:
                    conn.settimeout(5)
                    stream = conn.makefile("rb")
                    with stream:
                        headers = {}
                        while line := stream.readline().strip():
                            if b":" in line:
                                name, value = line.split(b":", 1)
                                headers[name.lower()] = value.strip()
                        if message is None:
                            conn.sendall(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                            observed.append(None)
                            return
                        key = headers[b"sec-websocket-key"] + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
                        accept = base64.b64encode(hashlib.sha1(key).digest())
                        conn.sendall(b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\n"
                                     b"Upgrade: websocket\r\nSec-WebSocket-Accept: " + accept + b"\r\n\r\n")
                        _, length = stream.read(2)
                        mask = stream.read(4)
                        payload = stream.read(length & 127)
                        observed.append(json.loads(bytes(b ^ mask[i % 4] for i, b in enumerate(payload))))
                        data = json.dumps(dict(ok=True, result=message)).encode()
                        conn.sendall(b"\x81\x7e" + len(data).to_bytes(2, "big") + data)

            legacy = dict(revision=1, status=status)
            stale = dict(legacy, build=dict(id="old"), engine_pid=1)
            for message, kind in [(None, "Other"), (legacy, "Legacy"), (stale, "Velto")]:
                with self.subTest(kind=kind):
                    observed = []
                    worker = threading.Thread(target=reply, args=(message, observed), daemon=True)
                    worker.start()
                    result = self.run_powershell("probe")
                    worker.join(5)
                    self.assertEqual(observed, [None if message is None else {"op": "status"}])
                    self.assertIn("VELTO_TEST_KIND " + kind, result.stdout, result.stderr)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("-Port", result.stderr)
                    self.assertEqual(self.calls(), [])

    def test_selects_u10_cursor_build_while_old_default_exes_still_exist(self):
        self.resolve()
        self.cargo_calls(1)
        self.assert_only_selected_binaries_were_used()
        for name in PROGRAMS.values():
            self.assertTrue((self.stale / f"{name}.exe").is_file())
            self.assertIn((self.selected / f"{name}.exe", ["--build-info"]), self.calls())

    def test_unchanged_build_reuses_cargo_fresh_artifacts(self):
        first = self.resolve()
        self.artifacts(fresh=True)
        self.assertEqual(self.resolve(), first)
        self.cargo_calls(2)
        self.assert_only_selected_binaries_were_used()

    def mock_bridge(self, version):
        source = self.root / "mock bridge"
        source.mkdir(exist_ok=True)
        for name in BRIDGE_FILES:
            (source / name).write_text(f"{name} {version}", encoding="ascii")

    def deployment(self):
        return {path.name: path.read_bytes() for path in self.use.iterdir() if path.is_file()}

    def test_deploy_switches_the_entire_build_and_optional_bridge(self):
        self.install(self.selected, STALE_BUILD)
        self.mock_bridge("old")
        self.resolve("deploy", STALE_BUILD)
        previous = self.deployment()
        self.install(self.selected, CURSOR_BUILD)
        self.mock_bridge("new")
        self.resolve("deploy")
        current = self.deployment()
        executables = [f"{name}.exe" for name in PROGRAMS.values()]
        for name in [*executables, *BRIDGE_FILES]:
            self.assertEqual(current[name], (self.selected / name).read_bytes())
            self.assertNotEqual(current[name], previous[name])
        self.assertFalse(list(self.use.glob("*.exe.json")))
        self.cargo_calls(2)

    def test_failed_update_preserves_the_last_complete_deployment(self):
        self.install(self.selected, STALE_BUILD)
        self.mock_bridge("old")
        previous = self.resolve("deploy", STALE_BUILD)
        files = self.deployment()
        self.install(self.selected, CURSOR_BUILD)
        self.mock_bridge("new")
        for failure in ("cargo", "mixed staging"):
            with self.subTest(failure=failure):
                self.artifacts(exit_code=101 if failure == "cargo" else 0)
                if failure == "mixed staging":
                    (self.root / "replace-ui").touch()
                result = self.run_powershell("deploy")
                self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                if failure == "mixed staging":
                    self.assertEqual((self.selected / "velto-gui.exe").read_bytes(),
                                     (self.stale / "velto-gui.exe").read_bytes())
                self.assertEqual(self.deployment(), files)
                self.assertEqual(self.resolve("reuse", STALE_BUILD), previous)
        self.cargo_calls(3)

    def test_reuse_rejects_missing_or_mixed_copies_without_building(self):
        self.resolve("deploy")
        for failure in ("mixed", "missing"):
            with self.subTest(failure=failure):
                gui = self.use / "velto-gui.exe"
                if failure == "mixed":
                    shutil.copy2(self.stale / gui.name, gui)
                else:
                    gui.unlink()
                result = self.run_powershell("reuse")
                self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                self.cargo_calls(1)

    def write_launcher_arguments(self, use_existing=False, **switches):
        # Keep every launcher invocation away from real services on the host.
        (self.root / "tools" / "Velto-Session.ps1").write_text(r"""
function Get-VeltoPortState {
    param($Port)
    if (!$server) { return [pscustomobject]@{ Kind = 'Free' } }
    [IO.File]::WriteAllText((Join-Path $env:VELTO_TEST_FIXTURE 'readiness-receipt'), '')
    [pscustomobject]@{ Kind = 'Velto'; BuildId = $resolvedBuild.Build.id; EngineId = $server.Id }
}
function Assert-VeltoPortState { param($State, $Port, $BuildId) }
""", encoding="ascii")
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        arguments = {
            "Project": "demo project.veltopack",
            "Settings": "test settings.json",
            "Actions": "trusted actions.json",
            "MediaDir": ["media one", "media two"],
            "Vst3Dir": ["vst scope"],
            "ClapDir": ["clap scope"],
            "Port": port,
            **switches,
        }
        if use_existing:
            arguments["UseExisting"] = True
        for key in ("Project", "Actions"):
            (self.caller / arguments[key]).touch()
        for key in ("MediaDir", "Vst2Dir", "Vst3Dir", "ClapDir"):
            for directory in arguments.get(key, []):
                (self.caller / directory).mkdir()
        write_json(self.root / "arguments.json", arguments)
        return arguments

    def assert_launcher_refused(self, diagnostic, **switches):
        self.write_launcher_arguments(**switches)
        result = self.run_powershell("launch")
        self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertRegex(result.stdout + result.stderr, diagnostic)
        self.cargo_calls(1)
        calls = self.calls()
        launches = [(exe, args) for exe, args in calls
                    if exe != self.cargo and args != ["--build-info"]]
        expected = []
        if switches.get("MidiPorts"):
            expected.append((self.use / "velto-engine.exe", ["--list-midi-ports"]))
        else:
            self.assert_only_selected_binaries_were_used()
        self.assertEqual(launches, expected)
        self.assertFalse((self.root / "readiness-receipt").exists())

    def test_launcher_refuses_mixed_binary_identities(self):
        shutil.copy2(self.stale / "velto-gui.exe", self.selected)
        self.assert_launcher_refused(
            r"(?i)mismatch|different build|same build|inconsistent|does not match",
        )

    def test_launcher_refuses_failed_incremental_build_with_existing_exes(self):
        self.artifacts(fresh=True, exit_code=101)
        self.assert_launcher_refused(r"(?i)build.*fail|cargo.*101")

    def test_launcher_passes_arguments_with_spaces_to_deployed_engine(self):
        self.assert_launcher_started(use_existing=False)

    def test_launcher_passes_each_vst2_directory_separately(self):
        self.assert_launcher_started(
            Vst2Dir=["first VST2 directory", "second VST2 directory"], Vst3Dir=[], ClapDir=[],
        )

    def mock_midi_selection(self, choice):
        ports = [
            {"id": MIDI_INPUT, "name": "Test Keyboard", "direction": "input"},
            {"id": MIDI_OTHER_INPUT, "name": "Other Keyboard", "direction": "input"},
            {"id": MIDI_OUTPUT, "name": "Test Output", "direction": "output"},
        ]
        write_json(self.root / "midi-ports.json", ports)
        (self.root / "midi-choice").write_text(choice, encoding="ascii")

    def test_launcher_forwards_explicit_legacy_device_grants(self):
        self.mock_midi_selection("1 3")
        result = self.assert_launcher_started(
            midi_ids=(MIDI_INPUT, MIDI_OUTPUT),
            MidiPorts=True, AllowAudioInput=True,
        )
        self.assertIn("available to all local session clients, including MCP", result.stdout)

    def test_launcher_forwards_legacy_recording_grant_on_its_own(self):
        self.assert_launcher_started(AllowAudioRecording=True)

    def test_launcher_starts_without_midi_grants_when_prompt_is_declined(self):
        self.mock_midi_selection("")
        self.assert_launcher_started(MidiPorts=True)

    def test_launcher_refuses_invalid_midi_selection_without_starting_desktop(self):
        self.mock_midi_selection("1 4")
        self.assert_launcher_refused("Invalid MIDI port number", MidiPorts=True)

    def test_launcher_refuses_failed_midi_enumeration_without_starting_desktop(self):
        self.assert_launcher_refused("Unable to list MIDI ports", MidiPorts=True)

    def test_use_existing_starts_without_cargo_or_build_outputs(self):
        self.resolve("deploy")
        self.cargo_calls(1)
        self.calls_dir.rename(self.root / "deploy calls")
        self.calls_dir.mkdir()
        self.cargo.unlink()
        self.selected.rename(self.root / "unavailable")
        self.assert_launcher_started(use_existing=True)
        for name in PROGRAMS.values():
            self.assertIn((self.use / f"{name}.exe", ["--build-info"]), self.calls())

    def assert_launcher_started(self, use_existing=False, midi_ids=(), **switches):
        args = self.write_launcher_arguments(use_existing, **switches)
        result = self.run_powershell("launch")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.cargo_calls(0 if use_existing else 1)
        calls = self.calls()
        for exe, _ in calls:
            self.assertTrue(exe.is_relative_to(self.root), exe)
            self.assertNotEqual(exe.parent, self.stale)
        launch = [(exe, argv) for exe, argv in calls
                  if exe != self.cargo and argv != ["--build-info"]]
        engine = self.use / "velto-engine.exe"
        expected = []
        if switches.get("MidiPorts"):
            expected.append((engine, ["--list-midi-ports"]))
        audio_flags = [flag for switch, flag in (
            ("AllowAudioInput", "--allow-audio-input"),
            ("AllowAudioRecording", "--allow-audio-recording"),
        ) if switches.get(switch)]
        plugin_flags = [arg for switch, flag in (
            ("Vst2Dir", "--vst2-dir"),
            ("Vst3Dir", "--vst3-dir"),
            ("ClapDir", "--clap-dir"),
        ) for directory in args.get(switch, []) for arg in (flag, str(self.caller / directory))]
        expected.append((engine, [
            str(self.caller / args["Project"]), "--port", str(args["Port"]), "--desktop",
            *[arg for port_id in midi_ids for arg in ("--allow-midi", port_id)],
            "--settings", str(self.caller / args["Settings"]),
            *audio_flags,
            "--media-dir", str(self.caller / args["MediaDir"][0]),
            "--media-dir", str(self.caller / args["MediaDir"][1]),
            *plugin_flags,
            "--actions", str(self.caller / args["Actions"]),
        ]))
        self.assertCountEqual(launch, expected)
        self.assertTrue((self.root / "readiness-receipt").exists())
        return result


if __name__ == "__main__":
    unittest.main()
