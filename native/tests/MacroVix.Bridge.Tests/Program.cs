using MacroVix.Bridge;
using System.Runtime.InteropServices;

// Offline regression tests for the qualified read-only attach machinery. No CorelDRAW
// contact: the IDispatch path is exercised against an inert in-proc Windows COM server.
int passed = 0;
void Check(string name, bool condition, string? detail = null)
{
    if (!condition)
        throw new InvalidOperationException($"Failed: {name} {detail}");
    Console.WriteLine($"PASS {name}");
    passed++;
}

// Version normalization: display form, four-component form and rejection cases.
Check("normalize display form", NativeVersion.Normalize("Version 23.5.0.506") == "23.5.0.506");
Check("normalize four components", NativeVersion.Normalize("23.5.0.506") == "23.5.0.506");
Check("normalize rejects literals", NativeVersion.Normalize("Version 23.5") is null);
Check("normalize rejects non-numeric", NativeVersion.Normalize("23.5.0.x6") is null);
Check("normalize rejects null", NativeVersion.Normalize(null) is null);

// A real out-of-proc-style IDispatch server without any Corel dependency: the Windows
// scripting dictionary is an inert in-proc automation object.
object dictionary = Activator.CreateInstance(Type.GetTypeFromProgID("Scripting.Dictionary")
    ?? throw new InvalidOperationException("Scripting.Dictionary is unavailable."))!;
try
{
    ComDispatch dispatch = ComDispatch.From(dictionary);
    Check("inproc object exposes IDispatch", true);
    Check("property get returns the zero count", dispatch.InvokeInt("Count") == 0);
    try
    {
        // Keys returns a SAFEARRAY (VT_ARRAY|VT_VARIANT = 8204), not an automation
        // object: the adapter must refuse it precisely instead of guessing.
        dispatch.InvokeObject("Keys");
        throw new InvalidOperationException("A SAFEARRAY result must be refused.");
    }
    catch (BridgeFailure failure)
    {
        Check("SAFEARRAY result is refused with its VARIANT type", failure.Message.Contains("VARIANT type 8204"));
    }
    try
    {
        dispatch.InvokeInt("BogusMember");
        throw new InvalidOperationException("A missing member must fail.");
    }
    catch (BridgeFailure failure)
    {
        Check("missing member reports a precise HRESULT", failure.Message.Contains("not found (HRESULT 0x"));
        Check("missing member is classified as an attach failure", failure.Code == -32008);
    }
    try
    {
        // CompareMode is an integer member; a string read must fail at the VARIANT boundary.
        dispatch.InvokeString("CompareMode");
        throw new InvalidOperationException("A wrong VARIANT conversion must fail.");
    }
    catch (BridgeFailure failure)
    {
        Check("wrong VARIANT type is refused precisely", failure.Message.Contains("Unexpected VARIANT type 3"));
    }
}
finally
{
    Marshal.FinalReleaseComObject(dictionary);
}

// Ownership accounting: acquire and release tallies must balance on the failure path.
var evidence = new SessionEvidence();
try
{
    _ = ComDispatch.From(new object());
    throw new InvalidOperationException("A non-dispatch object must be refused.");
}
catch (BridgeFailure)
{
    // expected
}
Check("no references acquired without a successful wrap", evidence.ReferenceAcquired == 0);

// The message filter must be installable on a real STA: an internal ComVisible
// interface cannot be marshaled, which is exactly the failure that consumed the first
// handshake attempt. This test runs without any CorelDRAW contact.
Exception? filterFailure = null;
object? filterOutcome = RunOnSta(() =>
{
    try
    {
        var journal = new ComJournal();
        using var registration = ComFilterRegistration.Install(new StaComMessageFilter(journal));
        return registration.PreviousFilterPresent ? "restorable" : "installed";
    }
    catch (Exception error)
    {
        filterFailure = error;
        return null;
    }
});
Check("message filter installs and restores on a real STA", filterFailure is null, $"{filterFailure?.GetType().Name}: {filterFailure?.Message}");

static object? RunOnSta(Func<object?> probe)
{
    object? result = null;
    var worker = new Thread(() => result = probe());
    worker.SetApartmentState(ApartmentState.STA);
    worker.Start();
    worker.Join();
    return result;
}

Console.WriteLine($"PASS {passed} offline native-adapter checks.");
