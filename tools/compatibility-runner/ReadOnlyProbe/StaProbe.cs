using System.ComponentModel;
using System.Runtime.ExceptionServices;
using System.Runtime.InteropServices;

namespace MacroVix.Feasibility;

internal sealed record PumpEvidence(uint CallerThreadId, uint StaThreadId, string Apartment, string ComApartment, bool PostedMessageReceived);

internal static class StaProbe
{
    private const uint RunProbe = 0x8000; // WM_APP, private to this thread.

    internal static T Run<T>(Func<PumpEvidence, T> probe, StaShutdownEvidence? shutdown = null)
    {
        uint callerThread = Windows.GetCurrentThreadId();
        T? result = default;
        ExceptionDispatchInfo? failure = null;
        var worker = new Thread(() =>
        {
            try
            {
                result = Pump(callerThread, probe, shutdown);
            }
            catch (Exception exception)
            {
                failure = ExceptionDispatchInfo.Capture(exception);
            }
        }) { Name = "MacroVix native feasibility STA" };
        worker.SetApartmentState(ApartmentState.STA);
        worker.Start();
        worker.Join();
        if (shutdown is not null)
            shutdown.WorkerJoined = true;
        failure?.Throw();
        return result!;
    }

    private static T Pump<T>(uint callerThread, Func<PumpEvidence, T> probe, StaShutdownEvidence? shutdown)
    {
        int initialization = Windows.CoInitializeEx(0, 2); // COINIT_APARTMENTTHREADED.
        Marshal.ThrowExceptionForHR(initialization);
        if (shutdown is not null)
            shutdown.ComInitialized = true;
        try
        {
            Marshal.ThrowExceptionForHR(Windows.CoGetApartmentType(out ComApartment apartment, out _));
            if (apartment is not (ComApartment.Sta or ComApartment.MainSta))
                throw new ProbeException("WRONG_COM_APARTMENT", "Windows did not report a single-threaded COM apartment.");

            // Force queue creation before posting work to the apartment's real Windows message pump.
            Windows.PeekMessage(out _, 0, 0, 0, 0);
            uint threadId = Windows.GetCurrentThreadId();
            if (!Windows.PostThreadMessage(threadId, RunProbe, 0, 0))
                throw new Win32Exception(Marshal.GetLastWin32Error());

            while (true)
            {
                int status = Windows.GetMessage(out NativeMessage message, 0, 0, 0);
                if (status == -1)
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                if (status == 0)
                    throw new ProbeException("STA_PUMP_STOPPED", "The message pump stopped before running the probe.");
                if (message.Window == 0 && message.Message == RunProbe)
                    return probe(new(callerThread, threadId, Thread.CurrentThread.GetApartmentState().ToString(), apartment.ToString(), true));
                Windows.TranslateMessage(in message);
                Windows.DispatchMessage(in message);
            }
        }
        finally
        {
            Windows.CoUninitialize();
            if (shutdown is not null)
                shutdown.ComUninitialized = true;
        }
    }
}

internal enum ComApartment
{
    Sta = 0,
    MainSta = 3
}

[StructLayout(LayoutKind.Sequential)]
internal struct NativeMessage
{
    public nint Window;
    public uint Message;
    public nuint WParam;
    public nint LParam;
    public uint Time;
    public int X;
    public int Y;
    public uint Private;
}

internal static partial class Windows
{
    [LibraryImport("kernel32.dll")]
    internal static partial uint GetCurrentThreadId();

    [LibraryImport("ole32.dll")]
    internal static partial int CoInitializeEx(nint reserved, uint flags);

    [LibraryImport("ole32.dll")]
    internal static partial void CoUninitialize();

    [LibraryImport("ole32.dll")]
    internal static partial int CoGetApartmentType(out ComApartment apartment, out int qualifier);

    [DllImport("oleaut32.dll", ExactSpelling = true)]
    internal static extern int GetActiveObject(in Guid clsid, nint reserved, [MarshalAs(UnmanagedType.IUnknown)] out object? value);

    [LibraryImport("user32.dll", EntryPoint = "PeekMessageW")]
    internal static partial int PeekMessage(out NativeMessage message, nint window, uint min, uint max, uint remove);

    [LibraryImport("user32.dll", EntryPoint = "PostThreadMessageW", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static partial bool PostThreadMessage(uint threadId, uint message, nuint wParam, nint lParam);

    [LibraryImport("user32.dll", EntryPoint = "GetMessageW", SetLastError = true)]
    internal static partial int GetMessage(out NativeMessage message, nint window, uint min, uint max);

    [LibraryImport("user32.dll")]
    internal static partial int TranslateMessage(in NativeMessage message);

    [LibraryImport("user32.dll", EntryPoint = "DispatchMessageW")]
    internal static partial nint DispatchMessage(in NativeMessage message);

    [LibraryImport("user32.dll")]
    internal static partial uint GetWindowThreadProcessId(nint window, out uint processId);
}
