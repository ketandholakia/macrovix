using System.Runtime.InteropServices;

namespace MacroVix.Feasibility;

internal sealed class ComIdentityTally
{
    public int Acquired { get; internal set; }
    public int Released { get; internal set; }
}

internal static class ComIdentity
{
    private static readonly Guid IUnknownId = new("00000000-0000-0000-C000-000000000046");

    internal static nint ReadWhileAlive(object instance, ComIdentityTally? tally = null)
    {
        RequireSta();
        nint identity = Marshal.GetIUnknownForObject(instance);
        try { return identity; }
        finally
        {
            Release(identity, tally);
            GC.KeepAlive(instance);
        }
    }

    internal static bool Same(object left, object right, ComIdentityTally? tally = null)
    {
        RequireSta();
        nint first = Marshal.GetIUnknownForObject(left);
        try
        {
            nint second = Marshal.GetIUnknownForObject(right);
            try { return first == second; }
            finally { Release(second, tally); }
        }
        finally
        {
            Release(first, tally);
            GC.KeepAlive(left);
            GC.KeepAlive(right);
        }
    }

    // An arbitrary interface pointer is never compared directly: ask each interface for IUnknown.
    internal static bool SameInterfaces(nint firstInterface, nint secondInterface, ComIdentityTally tally)
    {
        RequireSta();
        Guid iid = IUnknownId;
        Marshal.ThrowExceptionForHR(Marshal.QueryInterface(firstInterface, in iid, out nint first));
        try
        {
            Marshal.ThrowExceptionForHR(Marshal.QueryInterface(secondInterface, in iid, out nint second));
            try { return first == second; }
            finally { Release(second, tally); }
        }
        finally { Release(first, tally); }
    }

    private static void Release(nint identity, ComIdentityTally? tally)
    {
        if (tally is not null)
            tally.Acquired++;
        Marshal.Release(identity);
        if (tally is not null)
            tally.Released++;
    }

    private static void RequireSta()
    {
        if (Thread.CurrentThread.GetApartmentState() != ApartmentState.STA)
            throw new ProbeException("IDENTITY_REQUIRES_STA", "Compare native identity on the owning STA.");
    }
}
