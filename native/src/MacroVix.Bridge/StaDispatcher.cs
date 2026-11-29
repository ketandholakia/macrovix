using System.ComponentModel;
using System.Runtime.InteropServices;

namespace MacroVix.Bridge;

internal sealed partial class StaDispatcher : IDisposable
{
    private const uint WorkMessage = 0x8000;
    private const uint StopMessage = 0x8001;
    private readonly object gate = new();
    private readonly Queue<Action> work = new();
    private readonly TaskCompletionSource<uint> ready = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly Thread worker;
    private readonly uint threadId;
    private bool stopped;

    internal StaDispatcher()
    {
        worker = new Thread(Run) { Name = "MacroVix bridge STA", IsBackground = true };
        worker.SetApartmentState(ApartmentState.STA);
        worker.Start();
        threadId = ready.Task.WaitAsync(TimeSpan.FromSeconds(5)).GetAwaiter().GetResult();
    }

    internal Task<T> InvokeAsync<T>(Func<T> action)
    {
        var result = new TaskCompletionSource<T>(TaskCreationOptions.RunContinuationsAsynchronously);
        lock (gate)
        {
            ObjectDisposedException.ThrowIf(stopped, this);
            if (work.Count >= 32)
                throw new InvalidOperationException("Native dispatcher queue is full.");
            if (!PostThreadMessage(threadId, WorkMessage, 0, 0))
                throw new Win32Exception(Marshal.GetLastPInvokeError());
            work.Enqueue(() =>
            {
                try { result.SetResult(action()); }
                catch (Exception error) { result.SetException(error); }
            });
        }
        return result.Task;
    }

    internal static uint CurrentThreadId => GetCurrentThreadId();

    private void Run()
    {
        try
        {
            Marshal.ThrowExceptionForHR(CoInitializeEx(0, 2));
            try
            {
                PeekMessage(out _, 0, 0, 0, 0);
                ready.SetResult(CurrentThreadId);
                while (GetMessage(out Message message, 0, 0, 0) > 0)
                {
                    if (message.Window == 0 && message.Id == WorkMessage)
                    {
                        Action? pending;
                        lock (gate) work.TryDequeue(out pending);
                        pending?.Invoke();
                    }
                    else if (message.Window == 0 && message.Id == StopMessage)
                        break;
                    else
                    {
                        TranslateMessage(in message);
                        DispatchMessage(in message);
                    }
                }
            }
            finally { CoUninitialize(); }
        }
        catch (Exception error)
        {
            ready.TrySetException(error);
        }
    }

    public void Dispose()
    {
        lock (gate)
        {
            if (stopped) return;
            stopped = true;
            if (worker.IsAlive && !PostThreadMessage(threadId, StopMessage, 0, 0))
                throw new Win32Exception(Marshal.GetLastPInvokeError());
        }
        if (!worker.Join(TimeSpan.FromSeconds(5)))
            throw new TimeoutException("Native dispatcher did not stop normally.");
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Message
    {
        internal nint Window;
        internal uint Id;
        internal nuint WParam;
        internal nint LParam;
        internal uint Time;
        internal int X;
        internal int Y;
        internal uint Private;
    }

    [LibraryImport("kernel32.dll")]
    private static partial uint GetCurrentThreadId();
    [LibraryImport("ole32.dll")]
    private static partial int CoInitializeEx(nint reserved, uint flags);
    [LibraryImport("ole32.dll")]
    private static partial void CoUninitialize();
    [LibraryImport("user32.dll", EntryPoint = "PeekMessageW")]
    private static partial int PeekMessage(out Message message, nint window, uint min, uint max, uint remove);
    [LibraryImport("user32.dll", EntryPoint = "PostThreadMessageW", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool PostThreadMessage(uint thread, uint message, nuint wParam, nint lParam);
    [LibraryImport("user32.dll", EntryPoint = "GetMessageW")]
    private static partial int GetMessage(out Message message, nint window, uint min, uint max);
    [LibraryImport("user32.dll")]
    private static partial int TranslateMessage(in Message message);
    [LibraryImport("user32.dll", EntryPoint = "DispatchMessageW")]
    private static partial nint DispatchMessage(in Message message);
}
