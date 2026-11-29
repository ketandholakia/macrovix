using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Security.Principal;
using Microsoft.Win32.SafeHandles;

namespace MacroVix.Feasibility;

internal sealed record ProcessSnapshot(int Id, DateTime StartedUtc, string Path, int Session, string Architecture,
    string UserSid, bool Elevated, string Integrity)
{
    public static ProcessSnapshot Read(Process process)
    {
        using SafeProcessHandle handle = Windows.OpenProcess(0x1000, false, process.Id); // QUERY_LIMITED_INFORMATION
        if (handle.IsInvalid || !Windows.IsWow64Process2(handle, out ushort guest, out ushort host) ||
            !Windows.OpenProcessToken(handle, 0x0008, out SafeAccessTokenHandle token)) // TOKEN_QUERY
            throw new Win32Exception(Marshal.GetLastWin32Error());
        using (token)
        using (var identity = new WindowsIdentity(token.DangerousGetHandle()))
        {
            return new(process.Id, process.StartTime.ToUniversalTime(),
                process.MainModule?.FileName ?? throw new ProbeException("MISSING_PROCESS_PATH", "Could not establish the executable path."),
                process.SessionId, ArchitectureName(guest == 0 ? host : guest),
                identity.User?.Value ?? throw new ProbeException("MISSING_USER_SID", "Could not establish the Windows user."),
                ReadTokenInformation(token, 20, buffer => Marshal.ReadInt32(buffer) != 0), // TokenElevation
                ReadTokenInformation(token, 25, buffer => new SecurityIdentifier(Marshal.ReadIntPtr(buffer)).Value)); // TokenIntegrityLevel
        }
    }

    internal static void RequireSameContext(ProcessSnapshot probe, ProcessSnapshot target)
    {
        if (probe.Session != target.Session || probe.UserSid != target.UserSid ||
            probe.Elevated != target.Elevated || probe.Integrity != target.Integrity ||
            probe.Architecture != "x64" || target.Architecture != "x64")
            throw new ProbeException("PROCESS_CONTEXT_MISMATCH", "Probe and target must match user, interactive session, elevation, integrity and x64 architecture.");
    }

    private static string ArchitectureName(ushort machine) => machine switch
    {
        0x8664 => "x64",
        0x014C => "x86",
        0xAA64 => "arm64",
        _ => $"0x{machine:X4}"
    };

    private static T ReadTokenInformation<T>(SafeAccessTokenHandle token, int type, Func<nint, T> read)
    {
        _ = Windows.GetTokenInformation(token, type, 0, 0, out int size);
        if (size <= 0)
            throw new Win32Exception(Marshal.GetLastWin32Error());
        nint buffer = Marshal.AllocHGlobal(size);
        try
        {
            if (!Windows.GetTokenInformation(token, type, buffer, size, out _))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            return read(buffer);
        }
        finally
        {
            Marshal.FreeHGlobal(buffer);
        }
    }

    // Include every live CorelDRAW-named process so activation cannot hide a new or different build.
    internal static ProcessKey[] CorelProcessKeys() => WithCorelProcesses(process => new ProcessKey(process.Id, process.StartTime.ToUniversalTime()));

    internal static T[] WithCorelProcesses<T>(Func<Process, T> read)
    {
        Process[] candidates = Process.GetProcessesByName("CorelDRW");
        try
        {
            return candidates.Select(read).ToArray();
        }
        finally
        {
            foreach (Process candidate in candidates)
                candidate.Dispose();
        }
    }
}

internal sealed record ProcessKey(int Id, DateTime StartedUtc);

internal static partial class Windows
{
    [LibraryImport("kernel32.dll", SetLastError = true)]
    internal static partial SafeProcessHandle OpenProcess(uint access, [MarshalAs(UnmanagedType.Bool)] bool inherit, int processId);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool IsWow64Process2(SafeProcessHandle process, out ushort processMachine, out ushort nativeMachine);

    [LibraryImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool OpenProcessToken(SafeProcessHandle process, uint access, out SafeAccessTokenHandle token);

    [LibraryImport("advapi32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool GetTokenInformation(SafeAccessTokenHandle token, int type, nint buffer, int size, out int required);
}
