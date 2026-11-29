using System.Diagnostics;
using System.Runtime.InteropServices;
using Corel.Interop.VGCore;

namespace MacroVix.Feasibility;

internal static class RectangleProbe
{
    internal static RectangleCaseEvidence Run(IVGApplication application, MeasureUnit unit, ComCleanupEvidence cleanup,
        Action verifyProcess, Action<string, object> evidence, long started, DisposableRecovery recovery)
    {
        var result = new RectangleCaseEvidence(unit);
        evidence("RectangleCase", result);
        var registry = new ArtworkRegistry();
        result.Session = registry.Session;
        try
        {
            RunDisposable(application, cleanup, verifyProcess, started, result, (document, documentId) =>
                ExecuteRectangle(application, document, documentId, unit, cleanup, registry, result, verifyProcess, started, recovery), recovery);
        }
        finally { registry.AdvanceGeneration(); }
        return result;
    }

    internal static void RunDisposable(IVGApplication application, ComCleanupEvidence cleanup, Action verifyProcess,
        long started, DisposableDocumentEvidence result, Action<IVGDocument, nint> inspect, DisposableRecovery? recovery = null)
    {
        using var documents = cleanup.Own(ComJournal.Read("Application.Documents", () => application.Documents), "document-inventory");
        var baselineReferences = new List<OwnedReference<Document>>();
        try
        {
            HashSet<nint> baseline = DocumentInventory(documents.Value, cleanup, baselineReferences);
            result.DocumentCountBefore = baseline.Count;
            if (recovery is not null && baseline.Count != 0)
                throw new ProbeException("RECOVERY_BASELINE_CHANGED", "The reconciled zero-document inventory changed; no new disposable was created.");
            verifyProcess();
            RequireBudget(started);
            result.Creation.Begin();
            RecordState(result, "NOT_CREATED", recovery);
            long creationStart = Stopwatch.GetTimestamp();
            Document? created;
            try
            {
                created = ComJournal.Invoke("Application.CreateDocument", ComOperation.Mutation, () => application.CreateDocument());
                result.Creation.Returned();
            }
            catch (Exception failure)
            {
                result.Creation.NativeHResult = FormatHResult(failure);
                result.Cleanup = "WITHHELD_CREATE_OUTCOME_UNKNOWN";
                RecordState(result, "OWNERSHIP_UNCERTAIN", recovery);
                throw;
            }
            finally { result.Creation.DurationMs = Stopwatch.GetElapsedTime(creationStart).TotalMilliseconds; }
            using var document = cleanup.Own(created, "disposable-document");
            nint documentId = Identity(document.Value);
            HashSet<nint> expectedInventory = new(baseline) { documentId };
            try { RequireOwnedDocument(documents.Value, document.Value, cleanup, baseline, expectedInventory); }
            catch
            {
                RecordState(result, "OWNERSHIP_UNCERTAIN", recovery);
                throw;
            }
            result.DocumentCountWithDisposable = expectedInventory.Count;
            result.Creation.Verify(true);
            RecordState(result, "CREATED_AND_OWNED", recovery);
            RunOwnedCase(documents.Value, document.Value, cleanup, result, baseline, expectedInventory, verifyProcess,
                started, () => inspect(document.Value, documentId), recovery);
        }
        finally
        {
            for (int index = baselineReferences.Count - 1; index >= 0; index--)
                baselineReferences[index].Dispose();
        }
    }

    private static void RunOwnedCase(IVGDocuments documents, IVGDocument document, ComCleanupEvidence cleanup,
        DisposableDocumentEvidence result, HashSet<nint> baseline, HashSet<nint> expectedInventory, Action verifyProcess,
        long started, Action inspect, DisposableRecovery? recovery)
    {
        bool failed = true;
        try
        {
            inspect();
            failed = false;
        }
        finally
        {
            if (result.OperationOutcomeUncertain)
            {
                result.Cleanup = "WITHHELD_UNKNOWN_OPERATION_OUTCOME";
                RecordState(result, "CLEANUP_UNCONFIRMED", recovery);
            }
            else
            {
                try
                {
                    verifyProcess();
                    RequireBudget(started);
                    result.CleanupPhase = "prove-owned-document";
                    RequireOwnedDocument(documents, document, cleanup, baseline, expectedInventory);
                    result.CleanupOwnershipVerified = true;
                    if (result.DocumentName is not null && ComJournal.Read("Document.Name", () => document.Name) != result.DocumentName)
                        throw new ProbeException("DISPOSABLE_NAME_MISMATCH", "The disposable label changed; leave the document open.");
                    RequireBudget(started);
                    // This is the verified, unsaved document returned by this probe's CreateDocument call.
                    result.CleanupPhase = "check-dirty";
                    if (ComJournal.Read("Document.Dirty", () => document.Dirty))
                    {
                        result.CleanupPhase = "clear-dirty-on-owned-document";
                        RequireBudget(started);
                        ComJournal.Invoke("Document.Dirty set", ComOperation.Mutation, () => { document.Dirty = false; });
                    }
                    result.CleanupPhase = "verify-clean";
                    if (ComJournal.Read("Document.Dirty", () => document.Dirty))
                        throw new ProbeException("DISPOSABLE_DIRTY", "Cannot confirm that the disposable document will close without saving.");
                    RequireBudget(started);
                    result.CleanupPhase = "close";
                    RecordState(result, "CLOSE_REQUESTED", recovery);
                    result.ClosureOutcome = "UNKNOWN";
                    ComJournal.Invoke("Document.Close", ComOperation.Close, () => document.Close());
                    result.ClosureOutcome = "RETURNED";
                    result.CleanupPhase = "post-close-inventory";
                    HashSet<nint> remaining = DocumentInventory(documents, cleanup);
                    result.DocumentCountAfter = remaining.Count;
                    result.OriginalInventoryRestored = remaining.SetEquals(baseline);
                    if (!result.OriginalInventoryRestored)
                        throw new ProbeException("DOCUMENT_INVENTORY_CHANGED", "The original document inventory could not be confirmed after Close.");
                    result.Cleanup = "CONFIRMED";
                    RecordState(result, "CLOSED_CONFIRMED", recovery);
                }
                catch (Exception cleanupFailure)
                {
                    result.Cleanup = "FAILED_OR_UNCONFIRMED";
                    result.CleanupError = new { Type = cleanupFailure.GetType().Name, HResult = FormatHResult(cleanupFailure), Code = (cleanupFailure as ProbeException)?.Code };
                    if (result.ClosureOutcome != "NOT_DISPATCHED")
                    {
                        try
                        {
                            verifyProcess();
                            HashSet<nint> observed = DocumentInventory(documents, cleanup);
                            result.DocumentCountAfter = observed.Count;
                            result.OriginalInventoryRestored = observed.SetEquals(baseline);
                        }
                        catch (Exception reconciliationFailure)
                        {
                            result.CleanupReconciliationError = FormatHResult(reconciliationFailure);
                        }
                    }
                    RecordState(result, result.CleanupOwnershipVerified ? "CLEANUP_UNCONFIRMED" : "OWNERSHIP_UNCERTAIN", recovery);
                    if (!failed)
                        throw;
                }
            }
        }
    }

    private static void ExecuteRectangle(IVGApplication app, IVGDocument document, nint documentId, MeasureUnit unit,
        ComCleanupEvidence cleanup, ArtworkRegistry registry, RectangleCaseEvidence result, Action verifyProcess, long started,
        DisposableRecovery recovery)
    {
        using var pages = cleanup.Own(ComJournal.Read("Document.Pages", () => document.Pages), "disposable-pages");
        result.Pages = ComJournal.Read("Pages.Count", () => pages.Value.Count);
        if (result.Pages != 1)
            throw new ProbeException("UNEXPECTED_PAGE_LAYOUT", "The disposable fixture must have exactly one page.");
        using var page = cleanup.Own(ComJournal.Read("Pages.Item", () => pages.Value[1]), "disposable-page");
        using var layers = cleanup.Own(ComJournal.Read("Page.Layers", () => page.Value.Layers), "disposable-layers");
        result.Layers = ComJournal.Read("Layers.Count", () => layers.Value.Count);
        var chosen = NativeLayerOwnership.Select(document, page.Value, layers.Value, cleanup);
        using var layer = chosen.Layer;
        result.LayerOrdinal = chosen.Ordinal;
        result.Ownership = chosen.Facts;
        nint pageId = Identity(page.Value);
        nint layerId = Identity(layer.Value);

        ArtworkTarget IssueTarget()
        {
            ArtworkHandle doc = registry.Add(ArtworkKind.Document, documentId, owned: true);
            ArtworkHandle pg = registry.Add(ArtworkKind.Page, pageId, doc);
            return new(registry.Session, doc, pg, registry.Add(ArtworkKind.Layer, layerId, pg));
        }

        ArtworkTarget target = IssueTarget();
        RectangleGeometry fixture = RectangleGeometry.Fixture;
        registry.RequireTarget(true, target, fixture, documentId, pageId, layerId);
        result.DisposableId = Guid.NewGuid();
        result.DocumentName = $"MacroVix-Phase00-{result.DisposableId:N}";
        verifyProcess();
        RequireBudget(started);
        ComJournal.Invoke("Document.Name set", ComOperation.Mutation, () => { document.Name = result.DocumentName; });
        if (ComJournal.Read("Document.Name", () => document.Name) != result.DocumentName)
            throw new ProbeException("DISPOSABLE_NAME_MISMATCH", "The unique disposable label could not be confirmed.");
        RequireBudget(started);
        cdrUnit nativeUnit = ToCorelUnit(unit);
        ComJournal.Invoke("Document.Unit set", ComOperation.Mutation, () => { document.Unit = nativeUnit; });
        if (ComJournal.Read("Document.Unit", () => document.Unit) != nativeUnit)
            throw new ProbeException("DOCUMENT_UNIT_MISMATCH", "CorelDRAW did not confirm the requested document unit.");

        var pageBounds = new Bounds(ComJournal.Read("Page.LeftX", () => page.Value.LeftX),
            ComJournal.Read("Page.BottomY", () => page.Value.BottomY), ComJournal.Read("Page.RightX", () => page.Value.RightX),
            ComJournal.Read("Page.TopY", () => page.Value.TopY));
        double drawingOriginX = ComJournal.Read("Document.DrawingOriginX", () => document.DrawingOriginX);
        double drawingOriginY = ComJournal.Read("Document.DrawingOriginY", () => document.DrawingOriginY);
        double pageWidth = ComJournal.Read("Page.SizeWidth", () => page.Value.SizeWidth);
        double pageHeight = ComJournal.Read("Page.SizeHeight", () => page.Value.SizeHeight);
        if (!new[] { pageBounds.Left, pageBounds.Bottom, pageBounds.Right, pageBounds.Top, drawingOriginX, drawingOriginY, pageWidth, pageHeight }.All(double.IsFinite))
            throw new ProbeException("NONFINITE_NATIVE_PAGE", "CorelDRAW did not provide finite page coordinates.");
        result.NativeContext = new { Unit = nativeUnit.ToString(), DrawingOriginX = drawingOriginX, DrawingOriginY = drawingOriginY,
            ReferencePoint = ComJournal.Read("Document.ReferencePoint", () => document.ReferencePoint).ToString(),
            PageBounds = pageBounds, SizeWidth = pageWidth, SizeHeight = pageHeight };
        Bounds native = RectangleUnits.ToNative(fixture, unit, pageBounds.Left, pageBounds.Bottom);
        if (!(native.Right < pageBounds.Right && native.Top < pageBounds.Top))
            throw new ProbeException("FIXTURE_OUTSIDE_PAGE", "The selected page does not contain the canonical fixture.");
        result.ExpectedMm = fixture.Bounds;
        result.NativeRequest = native;

        using var shapes = cleanup.Own(ComJournal.Read("Layer.Shapes", () => layer.Value.Shapes), "target-shapes");
        result.InitialShapes = ShapeInventory(shapes.Value, cleanup);
        if (result.InitialShapes.Length != 0)
            throw new ProbeException("NONEMPTY_DISPOSABLE_LAYER", "The target layer in the new document is not empty.");
        target = VerifyLiveRejections(registry, target, IssueTarget, fixture, documentId, pageId, layerId,
            shapes.Value, cleanup, result);
        result.Target = target;
        RecordState(result, "READY", recovery);
        registry.Dispatch(true, target, fixture, Identity(document), Identity(page.Value), Identity(layer.Value), () =>
        {
            verifyProcess();
            NativeLayerOwnership.Verify(document, page.Value, layer.Value, cleanup);
            RequireBudget(started);
            ExecuteOne(app, document, layer.Value, shapes.Value, page.Value, nativeUnit, pageBounds, native, cleanup, result, recovery);
        });
    }

    private static ArtworkTarget VerifyLiveRejections(ArtworkRegistry registry, ArtworkTarget target, Func<ArtworkTarget> issue,
        RectangleGeometry fixture, nint document, nint page, nint layer, IVGShapes shapes, ComCleanupEvidence cleanup, RectangleCaseEvidence result)
    {
        void Reject(string code, bool approval, ArtworkTarget candidate, RectangleGeometry geometry)
        {
            int[] before = ShapeInventory(shapes, cleanup);
            var attempt = new MutationEvidence();
            try
            {
                registry.Dispatch(approval, candidate, geometry, document, page, layer,
                    () => throw new ProbeException("NEGATIVE_FIXTURE_ACCEPTED", "A negative fixture reached the dispatch boundary."));
            }
            catch (ProbeException failure) when (failure.Code == code) { attempt.ErrorCode = code; }
            int[] after = ShapeInventory(shapes, cleanup);
            result.NegativeCases.Add(new(code, attempt, before, after));
            if (!before.SequenceEqual(after))
                throw new ProbeException("NEGATIVE_INVENTORY_CHANGED", "A rejected request changed the target-layer inventory.");
        }

        Reject("MUTATION_DENIED", false, target, fixture);
        Reject("INVALID_GEOMETRY", true, target, fixture with { Width = 0 });
        Reject("INVALID_GEOMETRY", true, target, fixture with { X = double.PositiveInfinity });
        var foreign = registry.Add(ArtworkKind.Document, document);
        Reject("DOCUMENT_NOT_OWNED", true, target with { Document = foreign }, fixture);
        ArtworkTarget other = issue();
        Reject("TARGET_OWNERSHIP_MISMATCH", true, target with { Page = other.Page }, fixture);
        Reject("TARGET_OWNERSHIP_MISMATCH", true, target with { Layer = other.Layer }, fixture);
        registry.AdvanceGeneration();
        Reject("STALE_SESSION", true, target, fixture);
        target = issue();
        foreach ((ArtworkHandle handle, string code) in new[]
        {
            (target.Document, "STALE_DOCUMENT_HANDLE"), (target.Page, "STALE_PAGE_HANDLE"), (target.Layer, "STALE_LAYER_HANDLE")
        })
        {
            // Issue an independently valid target before retiring one of its real, COM-backed handles.
            ArtworkTarget current = issue();
            registry.RequireTarget(true, current, fixture, document, page, layer);
            registry.Retire(handle.Kind switch { ArtworkKind.Document => current.Document, ArtworkKind.Page => current.Page, _ => current.Layer });
            Reject(code, true, current, fixture);
        }
        return target;
    }

    private static void ExecuteOne(IVGApplication app, IVGDocument document, IVGLayer layer, IVGShapes shapes, IVGPage page, cdrUnit nativeUnit,
        Bounds pageBounds, Bounds native, ComCleanupEvidence cleanup, RectangleCaseEvidence result, DisposableRecovery recovery)
    {
        MutationEvidence operation = result.Operation;
        RecordState(result, "MUTATION_DISPATCHED", recovery);
        operation.Begin();
        long clock = Stopwatch.GetTimestamp();
        try
        {
            Shape? returned;
            try { returned = ComJournal.Invoke("Layer.CreateRectangle", ComOperation.Mutation,
                () => layer.CreateRectangle(native.Left, native.Top, native.Right, native.Bottom, 0, 0, 0, 0)); }
            finally { operation.DurationMs = Stopwatch.GetElapsedTime(clock).TotalMilliseconds; }
            operation.Returned();
            using var shape = cleanup.Own(returned, "returned-rectangle");
            result.ShapeId = ComJournal.Read("Shape.StaticID", () => shape.Value.StaticID);
            result.FinalShapes = ShapeInventory(shapes, cleanup);
            using var shapeLayer = cleanup.Own(ComJournal.Read("Shape.Layer", () => shape.Value.Layer), "shape-layer");
            using var shapePage = cleanup.Own(ComJournal.Read("Shape.Page", () => shape.Value.Page), "shape-page");
            using var pageShapes = cleanup.Own(ComJournal.Read("Page.Shapes", () => page.Shapes), "page-shapes");
            int[] pageInventory = ShapeInventory(pageShapes.Value, cleanup);
            result.FinalPageShapes = pageInventory;
            bool identityMatches = ComJournal.Read("Shape.Type", () => shape.Value.Type) == cdrShapeType.cdrRectangleShape && result.ShapeId > 0 &&
                result.FinalShapes.SequenceEqual(new[] { result.ShapeId }) && pageInventory.Contains(result.ShapeId) &&
                ComIdentity.Same(shapeLayer.Value, layer) &&
                NativeLayerOwnership.ReadPageClaim(shapePage.Value, document, layer, cleanup).Confirms(ComJournal.Read("Page.Index", () => page.Index));
            var (x, y, width, height) = ComJournal.Read("Shape.GetBoundingBox", () =>
            {
                shape.Value.GetBoundingBox(out double x, out double y, out double width, out double height, false);
                return (x, y, width, height);
            });
            if (!new[] { x, y, x + width, y + height }.All(double.IsFinite))
                throw new ProbeException("NONFINITE_NATIVE_BOUNDS", "CorelDRAW returned non-finite native bounds.");
            result.NativeMeasured = new(x, y, x + width, y + height);
            double ToMm(double value) => ComJournal.Read("Application.ConvertUnits", () => app.ConvertUnits(value, nativeUnit, cdrUnit.cdrMillimeter));
            var actual = new Bounds(ToMm(x - pageBounds.Left), ToMm(y - pageBounds.Bottom),
                ToMm(x + width - pageBounds.Left), ToMm(y + height - pageBounds.Bottom));
            Bounds expected = RectangleGeometry.Fixture.Bounds;
            if (!(new[] { actual.Left, actual.Bottom, actual.Right, actual.Top }.All(double.IsFinite)))
                throw new ProbeException("NONFINITE_NATIVE_BOUNDS", "CorelDRAW returned non-finite bounds.");
            result.MeasuredMm = actual;
            result.AbsoluteErrorsMm = Bounds.Errors(expected, actual);
            bool passed = identityMatches && expected.WithinTolerance(actual);
            operation.Verify(passed);
            if (!passed)
                throw new ProbeException("RECTANGLE_VERIFICATION_FAILED", "The shape identity, inventory or geometric bounds did not match the fixture.");
            RecordState(result, "MUTATION_VERIFIED", recovery);
        }
        catch (Exception failure)
        {
            operation.ErrorCode = (failure as ProbeException)?.Code;
            if (failure is COMException)
                operation.NativeHResult = FormatHResult(failure);
            if (operation.ReconciliationRequired)
            {
                try { operation.Observe(ShapeInventory(shapes, cleanup)); }
                catch (Exception inspectionFailure) { result.ReconciliationError = FormatHResult(inspectionFailure); }
            }
            throw;
        }
    }

    private static int[] ShapeInventory(IVGShapes shapes, ComCleanupEvidence cleanup)
    {
        var ids = new int[ComJournal.Read("Shapes.Count", () => shapes.Count)];
        for (int index = 0; index < ids.Length; index++)
        {
            using var shape = cleanup.Own(ComJournal.Read("Shapes.Item", () => shapes[index + 1]), "inventory-shape");
            ids[index] = ComJournal.Read("Shape.StaticID", () => shape.Value.StaticID);
        }
        return ids;
    }

    private static HashSet<nint> DocumentInventory(IVGDocuments documents, ComCleanupEvidence cleanup,
        List<OwnedReference<Document>>? retain = null)
    {
        var identities = new HashSet<nint>();
        int count = ComJournal.Read("Documents.Count", () => documents.Count);
        for (int index = 1; index <= count; index++)
        {
            var reference = cleanup.Own(ComJournal.Read("Documents.Item", () => documents[index]), "inventory-document");
            if (retain is not null)
                retain.Add(reference);
            try
            {
                if (!identities.Add(Identity(reference.Value)))
                    throw new ProbeException("AMBIGUOUS_DOCUMENT_INVENTORY", "Document identities are not unique.");
            }
            finally { if (retain is null) reference.Dispose(); }
        }
        return identities;
    }

    private static void RequireOwnedDocument(IVGDocuments documents, IVGDocument document, ComCleanupEvidence cleanup,
        HashSet<nint> baseline, HashSet<nint> expected)
    {
        RequireExclusiveDisposable(Identity(document), ComJournal.Read("Document.FilePath", () => document.FilePath),
            baseline, expected, DocumentInventory(documents, cleanup));
    }

    internal static void RequireExclusiveDisposable(nint id, string? path, HashSet<nint> baseline,
        HashSet<nint> expected, HashSet<nint> current)
    {
        if (id == 0 || baseline.Contains(id) || !expected.Contains(id) || !string.IsNullOrEmpty(path) ||
            !current.SetEquals(expected))
            throw new ProbeException("DISPOSABLE_OWNERSHIP_UNVERIFIED", "The probe cannot prove ownership of a new unsaved document; it will not close or edit it.");
    }

    private static nint Identity(object instance) => ComIdentity.ReadWhileAlive(instance);

    private static cdrUnit ToCorelUnit(MeasureUnit unit) => unit switch
    {
        MeasureUnit.Mm => cdrUnit.cdrMillimeter,
        MeasureUnit.In => cdrUnit.cdrInch,
        MeasureUnit.Pt => cdrUnit.cdrPoint,
        _ => throw new ProbeException("UNSUPPORTED_UNIT", "Unexpected document unit.")
    };

    private static void RequireBudget(long started)
    {
        if (Stopwatch.GetElapsedTime(started) >= TimeSpan.FromSeconds(25))
            throw new ProbeException("MUTATION_DEADLINE", "No further mutation may start after the probe's local deadline.");
    }

    private static string FormatHResult(Exception exception) => $"0x{exception.HResult:X8}";

    private static void RecordState(DisposableDocumentEvidence result, string state, DisposableRecovery? recovery)
    {
        result.Lifecycle = state;
        result.Transitions.Add(new(state, DateTimeOffset.UtcNow));
        if (recovery is not null && result is RectangleCaseEvidence rectangle)
            recovery.Transition(state, rectangle);
    }
}

internal sealed record NegativeRectangle(string Code, MutationEvidence Operation, int[] Before, int[] After);

internal class DisposableDocumentEvidence
{
    public string Lifecycle { get; set; } = "NOT_CREATED";
    public List<DocumentLifecycleTransition> Transitions { get; } = [];
    public string? CleanupPhase { get; set; }
    public string ClosureOutcome { get; set; } = "NOT_DISPATCHED";
    public bool CleanupOwnershipVerified { get; set; }
    public bool FurtherReconciliationRequired => OperationOutcomeUncertain ||
        (Lifecycle is "CLEANUP_UNCONFIRMED" or "OWNERSHIP_UNCERTAIN") && !OriginalInventoryRestored;
    public string? CleanupReconciliationError { get; set; }
    public string? DocumentName { get; set; }
    public int? DocumentCountBefore { get; set; }
    public int? DocumentCountWithDisposable { get; set; }
    public int? DocumentCountAfter { get; set; }
    public bool OriginalInventoryRestored { get; set; }
    public MutationEvidence Creation { get; } = new();
    public string Cleanup { get; set; } = "NOT_STARTED_OR_UNVERIFIED";
    public object? CleanupError { get; set; }
    internal virtual bool OperationOutcomeUncertain => false;
}

internal sealed record DocumentLifecycleTransition(string State, DateTimeOffset Utc);

internal sealed class RectangleCaseEvidence(MeasureUnit unit) : DisposableDocumentEvidence
{
    public string Unit { get; } = unit.ToString();
    public ArtworkSession? Session { get; set; }
    public ArtworkTarget? Target { get; set; }
    public Guid DisposableId { get; set; }
    public int Pages { get; set; }
    public int Layers { get; set; }
    public int LayerOrdinal { get; set; }
    public LayerOwnershipFacts? Ownership { get; set; }
    public object? NativeContext { get; set; }
    public Bounds? ExpectedMm { get; set; }
    public Bounds? NativeRequest { get; set; }
    public Bounds? NativeMeasured { get; set; }
    public Bounds? MeasuredMm { get; set; }
    public BoundErrors? AbsoluteErrorsMm { get; set; }
    public int[]? InitialShapes { get; set; }
    public int[]? FinalShapes { get; set; }
    public int[]? FinalPageShapes { get; set; }
    public int ShapeId { get; set; }
    public List<NegativeRectangle> NegativeCases { get; } = [];
    public MutationEvidence Operation { get; } = new();
    internal override bool OperationOutcomeUncertain => Operation.ReconciliationRequired;
    public string? ReconciliationError { get; set; }
}
