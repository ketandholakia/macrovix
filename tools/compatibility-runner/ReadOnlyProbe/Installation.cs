using System.Diagnostics;
using System.Reflection.PortableExecutable;
using Microsoft.Win32;

namespace MacroVix.Feasibility;

internal sealed record Installation(string ProgId, Guid Clsid, string LocalServer32, string Executable, string Build, Guid TypeLibraryId,
    string RegisteredTypeLibrary, string TypeLibraryPath, string RegistryView, string BinaryArchitecture)
{
    internal const string LabBuild = "23.5.0.506";
    private const string LabProgId = "CorelDRAW.Application.23";
    private static readonly Guid LabClassId = new("6A5C0002-73E0-4955-850D-3E7D59090A50");
    private static readonly Guid LabLibraryId = new("FBF4300F-D921-11D1-B806-00A0C90646A9");
    private const string LabRegistryLibrary = "17.5";

    public static Installation Discover()
    {
        // Read only: a COM registration can be inspected without activating a class.
        using RegistryKey classes = RegistryKey.OpenBaseKey(RegistryHive.ClassesRoot, Microsoft.Win32.RegistryView.Registry64);
        Guid clsid = ReadGuid(classes, $@"{LabProgId}\CLSID");
        if (clsid != LabClassId)
            throw new ProbeException("UNEXPECTED_CLSID", "The 64-bit registration does not match the qualified lab candidate.");
        string classPath = $@"CLSID\{clsid:B}";
        string command = Read(classes, $@"{classPath}\LocalServer32");
        int endQuote = command.StartsWith('"') ? command.IndexOf('"', 1) : -1;
        if (endQuote <= 1)
            throw new ProbeException("UNRECOGNIZED_SERVER_PATH", "Expected a quoted LocalServer32 executable path.");
        string executable = ExistingAbsolutePath(command[1..endQuote]);
        string build = FileVersionInfo.GetVersionInfo(executable).ProductVersion ?? "";
        using var image = new PEReader(File.OpenRead(executable));
        if (!Path.GetFileName(executable).Equals("CorelDRW.exe", StringComparison.OrdinalIgnoreCase) ||
            build != LabBuild || image.PEHeaders.CoffHeader.Machine != Machine.Amd64)
            throw new ProbeException("UNEXPECTED_SERVER", "The registered server is not the 2021 x64 lab build.");

        Guid libraryId = ReadGuid(classes, $@"{classPath}\TypeLib");
        if (libraryId != LabLibraryId)
            throw new ProbeException("UNEXPECTED_TYPE_LIBRARY", "The registered type-library ID does not match the lab candidate.");
        string libraryPath = ExistingAbsolutePath(Read(classes, $@"TypeLib\{libraryId:B}\{LabRegistryLibrary}\0\win32"));
        return new(LabProgId, clsid, command, executable, build, libraryId, LabRegistryLibrary, libraryPath, "64-bit", "x64");
    }

    private static Guid ReadGuid(RegistryKey root, string path) =>
        Guid.TryParse(Read(root, path), out Guid guid)
            ? guid : throw new ProbeException("INVALID_COM_REGISTRATION", $"Registry value '{path}' is not a GUID.");

    private static string Read(RegistryKey root, string path)
    {
        using RegistryKey? key = root.OpenSubKey(path);
        return key?.GetValue(null) as string
            ?? throw new ProbeException("REGISTRATION_NOT_FOUND", $"No default registry value for '{path}'.");
    }

    private static string ExistingAbsolutePath(string path) =>
        Path.IsPathFullyQualified(path) && File.Exists(path) ? Path.GetFullPath(path)
            : throw new ProbeException("REGISTERED_FILE_NOT_FOUND", "Expected an existing absolute registration path.");
}

internal sealed class SelectedProcess : IDisposable
{
    private readonly Process process;
    private readonly DateTime startedUtc;
    public int Id => process.Id;
    public int SessionId { get; }
    public DateTime StartedUtc => startedUtc;
    public ProcessSnapshot Snapshot { get; }

    private SelectedProcess(Process process, Installation installation, DateTime? expectedStartUtc)
    {
        this.process = process;
        // Open and hold a process handle across attachment to detect exit/PID reuse.
        _ = process.SafeHandle;
        SessionId = process.SessionId;
        using Process self = Process.GetCurrentProcess();
        if (SessionId != self.SessionId || SessionId == 0 ||
            !string.Equals(process.MainModule?.FileName, installation.Executable, StringComparison.OrdinalIgnoreCase))
            throw new ProbeException("WRONG_PROCESS", "Selected PID is not the registered CorelDRAW executable in this interactive session.");
        Snapshot = ProcessSnapshot.Read(process);
        startedUtc = Snapshot.StartedUtc;
        if (expectedStartUtc.HasValue && expectedStartUtc != StartedUtc)
            throw new ProbeException("STALE_PROCESS_SNAPSHOT", "The selected PID has a different creation time.");
        ProcessSnapshot.RequireSameContext(ProcessSnapshot.Read(self), Snapshot);
    }

    public static SelectedProcess Open(int pid, Installation installation, DateTime? expectedStartUtc)
    {
        Process process;
        try
        {
            process = Process.GetProcessById(pid);
        }
        catch (ArgumentException)
        {
            throw new ProbeException("PROCESS_NOT_FOUND", "Selected PID is not running.");
        }
        try
        {
            return new(process, installation, expectedStartUtc);
        }
        catch
        {
            process.Dispose();
            throw;
        }
    }

    public uint VerifyWindow(nint hwnd, Action<uint>? recordOwner = null)
    {
        uint thread = Windows.GetWindowThreadProcessId(hwnd, out uint ownerPid);
        recordOwner?.Invoke(ownerPid);
        if (hwnd == 0 || thread == 0 || ownerPid != Id || process.HasExited)
            throw new ProbeException("PROCESS_IDENTITY_UNVERIFIED", "CorelDRAW's application window does not identify the selected live process.");
        using Process owner = Process.GetProcessById((int)ownerPid);
        VerifyIdentity(Snapshot, ProcessSnapshot.Read(owner), hwnd, thread);
        return ownerPid;
    }

    internal static void VerifyIdentity(ProcessSnapshot expected, ProcessSnapshot actual, nint hwnd, uint thread)
    {
        if (hwnd == 0 || thread == 0 || expected.Id != actual.Id || expected.StartedUtc != actual.StartedUtc ||
            expected.Session != actual.Session || expected.Architecture != actual.Architecture ||
            !string.Equals(expected.Path, actual.Path, StringComparison.OrdinalIgnoreCase))
            throw new ProbeException("PROCESS_IDENTITY_UNVERIFIED", "Application window owner does not match the selected process snapshot.");
        ProcessSnapshot.RequireSameContext(expected, actual);
    }

    public void Dispose() => process.Dispose();
}
