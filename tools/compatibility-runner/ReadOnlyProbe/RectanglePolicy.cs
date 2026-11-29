namespace MacroVix.Feasibility;

internal enum MeasureUnit { Mm, In, Pt }
internal enum ArtworkKind { Document, Page, Layer }
internal sealed record ArtworkSession(Guid Id, int Generation);
internal sealed record ArtworkHandle(Guid Id, ArtworkSession Session, ArtworkKind Kind);
internal sealed record ArtworkTarget(ArtworkSession Session, ArtworkHandle Document, ArtworkHandle Page, ArtworkHandle Layer);
internal sealed record Bounds(double Left, double Bottom, double Right, double Top)
{
    public double Width => Right - Left;
    public double Height => Top - Bottom;
    internal static BoundErrors Errors(Bounds expected, Bounds actual) => new(
        Math.Abs(expected.Left - actual.Left), Math.Abs(expected.Bottom - actual.Bottom),
        Math.Abs(expected.Right - actual.Right), Math.Abs(expected.Top - actual.Top));
    internal bool WithinTolerance(Bounds actual) =>
        new[] { Left - actual.Left, Bottom - actual.Bottom, Right - actual.Right, Top - actual.Top }
            .All(delta => double.IsFinite(delta) && Math.Abs(delta) <= 0.01);
}

internal sealed record BoundErrors(double Left, double Bottom, double Right, double Top);

internal sealed record RectangleGeometry(double X, double Y, double Width, double Height)
{
    internal static readonly RectangleGeometry Fixture = new(20, 30, 40, 25);
    public Bounds Bounds => new(X, Y, X + Width, Y + Height);
    internal void Validate()
    {
        if (!new[] { X, Y, Width, Height, Bounds.Right, Bounds.Top }.All(double.IsFinite) ||
            Width <= 0 || Height <= 0 || Bounds.Right <= X || Bounds.Top <= Y)
            throw new ProbeException("INVALID_GEOMETRY", "Expected representable finite coordinates and positive dimensions.");
    }
}

internal static class RectangleUnits
{
    internal static double MillimetersPerUnit(MeasureUnit unit) => unit switch
    {
        MeasureUnit.Mm => 1,
        MeasureUnit.In => 25.4,
        MeasureUnit.Pt => 25.4 / 72,
        _ => throw new ProbeException("UNSUPPORTED_UNIT", "The document unit is outside the lab fixture.")
    };

    internal static Bounds ToNative(RectangleGeometry rectangle, MeasureUnit unit, double originX, double originY)
    {
        rectangle.Validate();
        double scale = MillimetersPerUnit(unit);
        Bounds mm = rectangle.Bounds;
        var native = new Bounds(originX + mm.Left / scale, originY + mm.Bottom / scale,
            originX + mm.Right / scale, originY + mm.Top / scale);
        new RectangleGeometry(native.Left, native.Bottom, native.Width, native.Height).Validate();
        return native;
    }
}

internal sealed class ArtworkRegistry
{
    private sealed record Entry(ArtworkHandle Handle, Guid? Parent, nint Identity, bool Owned);
    private readonly Dictionary<Guid, Entry> entries = [];
    public ArtworkSession Session { get; private set; } = new(Guid.NewGuid(), 1);

    internal ArtworkHandle Add(ArtworkKind kind, nint identity, ArtworkHandle? parent = null, bool owned = false)
    {
        var handle = new ArtworkHandle(Guid.NewGuid(), Session, kind);
        entries.Add(handle.Id, new(handle, parent?.Id, identity, owned));
        return handle;
    }

    internal void Retire(ArtworkHandle handle) => entries.Remove(handle.Id);
    internal void AdvanceGeneration()
    {
        entries.Clear();
        Session = Session with { Generation = checked(Session.Generation + 1) };
    }

    internal void RequireTarget(bool approved, ArtworkTarget target, RectangleGeometry geometry,
        nint document, nint page, nint layer)
    {
        if (!approved)
            throw new ProbeException("MUTATION_DENIED", "Explicit disposable artwork authorization is required.");
        if (target.Session != Session)
            throw new ProbeException("STALE_SESSION", "The selected session generation is no longer live.");
        Entry documentEntry = Resolve(target.Document, ArtworkKind.Document);
        Entry pageEntry = Resolve(target.Page, ArtworkKind.Page);
        Entry layerEntry = Resolve(target.Layer, ArtworkKind.Layer);
        if (!documentEntry.Owned)
            throw new ProbeException("DOCUMENT_NOT_OWNED", "The target document is not owned by this probe.");
        if (pageEntry.Parent != target.Document.Id || layerEntry.Parent != target.Page.Id ||
            documentEntry.Identity != document || pageEntry.Identity != page || layerEntry.Identity != layer)
            throw new ProbeException("TARGET_OWNERSHIP_MISMATCH", "Target ancestry or native identity does not match.");
        geometry.Validate();
    }

    internal void Dispatch(bool approved, ArtworkTarget target, RectangleGeometry geometry,
        nint document, nint page, nint layer, Action mutation)
    {
        RequireTarget(approved, target, geometry, document, page, layer);
        mutation();
    }

    private Entry Resolve(ArtworkHandle handle, ArtworkKind kind)
    {
        if (handle.Session != Session || handle.Kind != kind || !entries.TryGetValue(handle.Id, out Entry? entry) ||
            entry.Handle != handle)
            throw new ProbeException($"STALE_{kind.ToString().ToUpperInvariant()}_HANDLE", "The typed object handle is no longer live.");
        return entry;
    }
}

internal sealed class MutationEvidence
{
    public Guid CorrelationId { get; } = Guid.NewGuid();
    public bool Dispatched { get; private set; }
    public string Response { get; private set; } = "NONE";
    public string Outcome { get; private set; } = "NOT_DISPATCHED";
    public string? ErrorCode { get; set; }
    public string? NativeHResult { get; set; }
    public double? DurationMs { get; set; }
    public int[]? ReconciliationInventory { get; private set; }
    public bool ReconciliationRequired => Outcome == "UNKNOWN";

    internal void Begin()
    {
        if (Dispatched)
            throw new ProbeException("MUTATION_REPLAY_DENIED", "A dispatched operation cannot be replayed.");
        Dispatched = true;
        Outcome = "UNKNOWN";
    }

    internal void Returned()
    {
        if (!ReconciliationRequired)
            throw new ProbeException("MUTATION_STATE_INVALID", "A native response needs a pending dispatch.");
        Response = "RETURNED";
    }

    internal void Verify(bool passed)
    {
        if (!ReconciliationRequired || Response != "RETURNED")
            throw new ProbeException("MUTATION_STATE_INVALID", "A terminal outcome needs a native response and verification.");
        Outcome = passed ? "SUCCEEDED" : "FAILED";
    }
    internal void Observe(int[] inventory) => ReconciliationInventory = inventory;
}
