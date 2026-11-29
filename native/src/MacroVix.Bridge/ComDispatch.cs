using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;

namespace MacroVix.Bridge;

/// <summary>
/// Minimal deterministic IDispatch invoker. The production adapter never uses the DLR:
/// every automation read goes through <see cref="ComDispatch.Invoke"/> so failures are
/// precise HRESULTs instead of binder exceptions, and the exact invoke path is
/// regression-testable offline against any in-proc IDispatch server.
/// </summary>
internal sealed class ComDispatch
{
    private const ushort DispatchMethod = 1;       // DISPATCH_METHOD
    private const ushort DispatchPropertyGet = 2;  // DISPATCH_PROPERTYGET
    private const ushort VtEmpty = 0;
    private const ushort VtNull = 1;
    private const ushort VtI4 = 3;
    private const ushort VtR8 = 5;
    private const ushort VtBstr = 8;
    private const ushort VtDispatch = 9;
    private const ushort VtBool = 11;

    private readonly IDispatch dispatch;
    private readonly object owningObject;

    private ComDispatch(IDispatch dispatch, object owningObject)
    {
        this.dispatch = dispatch;
        this.owningObject = owningObject;
    }

    /// <summary>The RCW this wrapper owns; released at session detach.</summary>
    internal object OwningObject => owningObject;

    /// <summary>Query the activated object for IDispatch and own the resulting RCW.</summary>
    internal static ComDispatch From(object instance)
    {
        if (instance is IDispatch direct)
            return new(direct, instance);
        throw new BridgeFailure(-32008, "The activated object does not expose IDispatch.");
    }

    internal int InvokeInt(string member)
    {
        DispatchValue value = Invoke(member);
        return value.Vt switch
        {
            VtI4 => (int)value.Value,
            VtBool => value.Value != 0 ? 1 : 0,
            _ => throw new BridgeFailure(-32008, $"Unexpected VARIANT type {value.Vt} for the '{member}' integer read."),
        };
    }

    internal string InvokeString(string member)
    {
        DispatchValue value = Invoke(member);
        return value.Vt switch
        {
            VtBstr => Marshal.PtrToStringBSTR(value.Value) ?? "",
            _ => throw new BridgeFailure(-32008, $"Unexpected VARIANT type {value.Vt} for the '{member}' string read."),
        };
    }

    /// <summary>Invoke a property returning an object and wrap its dispatch pointer.</summary>
    internal ComDispatch InvokeObject(string member)
    {
        DispatchValue value = Invoke(member);
        if (value.Vt != VtDispatch || value.Value == 0)
            throw new BridgeFailure(-32008, $"The '{member}' read returned no dispatch object (VARIANT type {value.Vt}).");
        // GetObjectForIUnknown takes its own reference; release the raw pointer we own.
        object rcw = Marshal.GetObjectForIUnknown(value.Value);
        Marshal.Release(value.Value);
        if (rcw is not IDispatch direct)
            throw new BridgeFailure(-32008, $"The '{member}' object does not expose IDispatch.");
        return new ComDispatch(direct, rcw);
    }

    /// <summary>Invoke a property getter and convert the VARIANT; HRESULTs are preserved.</summary>
    internal DispatchValue Invoke(string member) => Invoke(member, (ushort)(DispatchMethod | DispatchPropertyGet));

    internal unsafe DispatchValue Invoke(string member, ushort flags)
    {        int dispatchId = GetDispatchId(member);
        // Raw pointers with explicitly zeroed native memory: a NULL riid, an empty
        // DISPPARAMS (no arguments), a result VARIANT, an EXCEPINFO and an argument
        // error slot. This keeps the invoke deterministic and free of binder behavior.
        nint dispparams = Marshal.AllocCoTaskMem(24);
        nint result = Marshal.AllocCoTaskMem(16);
        nint exceptionInfo = Marshal.AllocCoTaskMem(Marshal.SizeOf<EXCEPINFO>());
        nint argumentError = Marshal.AllocCoTaskMem(4);
        nint iid = Marshal.AllocCoTaskMem(16);
        try
        {
            new Span<byte>(dispparams.ToPointer(), 24).Clear();
            new Span<byte>(result.ToPointer(), 16).Clear();
            new Span<byte>(exceptionInfo.ToPointer(), Marshal.SizeOf<EXCEPINFO>()).Clear();
            new Span<byte>(argumentError.ToPointer(), 4).Clear();
            new Span<byte>(iid.ToPointer(), 16).Clear();
            int hr = dispatch.Invoke(dispatchId, iid, 0, flags,
                dispparams, result, exceptionInfo, argumentError);
            if (hr != 0)
                throw new BridgeFailure(-32008, $"The '{member}' read failed with HRESULT 0x{hr:X8}.");
            var returned = Marshal.PtrToStructure<VARIANT>(result);
            if (returned.Vt == 0)
                throw new BridgeFailure(-32008, $"The '{member}' read returned no value.");
            return new DispatchValue(returned.Vt, returned.Value);
        }
        finally
        {
            Marshal.FreeCoTaskMem(dispparams);
            Marshal.FreeCoTaskMem(result);
            Marshal.FreeCoTaskMem(exceptionInfo);
            Marshal.FreeCoTaskMem(argumentError);
            Marshal.FreeCoTaskMem(iid);
        }
    }

    private unsafe int GetDispatchId(string member)
    {
        // The automatic int[] copy-back for ComImport interfaces is unreliable here
        // (observed: S_OK with every id read as zero), so all GetIDsOfNames arguments
        // are marshaled explicitly and the identifier is read from native memory.
        nint iid = Marshal.AllocCoTaskMem(16);
        nint name = Marshal.StringToCoTaskMemUni(member);
        nint names = Marshal.AllocCoTaskMem(8);
        nint ids = Marshal.AllocCoTaskMem(4);
        try
        {
            new Span<byte>(iid.ToPointer(), 16).Clear();
            *(nint*)names = name;
            new Span<byte>(ids.ToPointer(), 4).Clear();
            int hr = dispatch.GetIDsOfNames(iid, names, 1, 0, ids);
            if (hr != 0)
                throw new BridgeFailure(-32008, $"The '{member}' member was not found (HRESULT 0x{hr:X8}).");
            return Marshal.ReadInt32(ids);
        }
        finally
        {
            Marshal.FreeCoTaskMem(iid);
            Marshal.FreeCoTaskMem(name);
            Marshal.FreeCoTaskMem(names);
            Marshal.FreeCoTaskMem(ids);
        }
    }}

/// <summary>Type-tagged, owned VARIANT value converted at the boundary.</summary>
internal readonly struct DispatchValue
{
    internal DispatchValue(ushort vt, nint value)
    {
        Vt = vt;
        Value = value;
    }

    internal ushort Vt { get; }
    internal nint Value { get; }
}

[ComImport, Guid("00020400-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IDispatch
{
    [PreserveSig] int GetTypeInfoCount(out int count);
    [PreserveSig] int GetTypeInfo(uint index, int lcid, out System.Runtime.InteropServices.ComTypes.ITypeInfo info);
    [PreserveSig] int GetIDsOfNames(nint iid, nint names, int count, int lcid, nint dispatchIds);
    [PreserveSig] int Invoke(int dispatchId, nint iid, int lcid, ushort flags, nint dispparams, nint result, nint exceptionInfo, nint argumentError);
}

/// <summary>Bare VARIANT for out-of-proc property reads; only the value slot is read.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct VARIANT
{
    public ushort Vt;
    public ushort Reserved1;
    public ushort Reserved2;
    public ushort Reserved3;
    public nint Value;
}
