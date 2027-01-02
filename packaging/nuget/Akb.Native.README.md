# Akb.Native

Native [akb](https://github.com/machineink/akb) executables for .NET applications:

- `akb`: the agentic-first CLI for Open Knowledge Format (OKF v0.3) and AI-XF knowledge bundles
  (validate, search, graph, LinkML, SPARQL/SHACL, ontologies, agent memory, MCP, OCI push/pull);
- `akb-server`: an OCI Distribution v1.1 registry for knowledge bundles with an AI-XF federation API.

They are plain native programs (Rust, no .NET dependency), shipped as NuGet native runtime assets:

```
runtimes/linux-x64/native/akb        runtimes/linux-x64/native/akb-server
runtimes/linux-arm64/native/akb      runtimes/linux-arm64/native/akb-server
runtimes/osx-x64/native/akb          runtimes/osx-x64/native/akb-server
runtimes/osx-arm64/native/akb        runtimes/osx-arm64/native/akb-server
runtimes/win-x64/native/akb.exe      runtimes/win-x64/native/akb-server.exe
runtimes/win-arm64/native/akb.exe    runtimes/win-arm64/native/akb-server.exe
```

The Linux builds are statically linked (musl) and run on any distribution.

## Locating the executables

```bash
dotnet add package Akb.Native
```

NuGet copies native assets into the build output:

- With a `RuntimeIdentifier` (for example `dotnet publish -r linux-x64`), the files for that RID
  are copied next to your application: `Path.Combine(AppContext.BaseDirectory, "akb")`.
- Without one (a portable, framework-dependent build), every RID is copied under
  `runtimes/<rid>/native/` in the output directory.

```csharp
using System.Diagnostics;
using System.Runtime.InteropServices;

static string AkbPath(string name = "akb")
{
    var exe = OperatingSystem.IsWindows() ? name + ".exe" : name;
    var local = Path.Combine(AppContext.BaseDirectory, exe);
    if (File.Exists(local)) return local;
    var os = OperatingSystem.IsWindows() ? "win" : OperatingSystem.IsMacOS() ? "osx" : "linux";
    var arch = RuntimeInformation.OSArchitecture == Architecture.Arm64 ? "arm64" : "x64";
    return Path.Combine(AppContext.BaseDirectory, "runtimes", $"{os}-{arch}", "native", exe);
}

var psi = new ProcessStartInfo(AkbPath(), ["validate", "./kb"]) { RedirectStandardOutput = true };
using var p = Process.Start(psi)!;
Console.WriteLine(p.StandardOutput.ReadToEnd()); // JSON report
p.WaitForExit();                                 // exit code 0 = valid, 1 = findings
```

On Linux and macOS, NuGet packages do not record the executable bit, so the copied files may not
be executable: set it once before the first launch, for example with `File.SetUnixFileMode`.

For the `akb` command on your PATH, install the .NET tool instead: `dotnet tool install -g akb`.

akb's code is licensed under Apache-2.0. The akb executable embeds ontologies under their own
licences (CC-BY-4.0, CC-BY-1.0, CC-BY-SA-3.0, MIT, PDDL-1.0, W3C-20150513, OGC-1.0,
Community-Spec-1.0 and terms with no SPDX identifier); the package's LICENSE file is akb's licence
followed by NOTICE, which lists them. akb-server contains none of them.
https://github.com/machineink/akb
