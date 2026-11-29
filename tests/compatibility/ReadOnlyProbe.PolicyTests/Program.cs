using MacroVix.Feasibility;
using System.Runtime.InteropServices;

// Lab policy fixtures: no ROT lookups, COM activation, or CorelDRAW access.
const string timestamp = "2026-11-27T12:17:43.4071010Z";
const string allow = "--allow-local-server-activation";
DateTime started = DateTime.Parse(timestamp, null, System.Globalization.DateTimeStyles.RoundtripKind);
var expected = new ProcessSnapshot(123, started, @"C:\Lab\CorelDRW.exe", 1, "x64", "test-user", false, "test-medium");
var selected = new ProcessKey(expected.Id, started);
int passed = 0;

Check("legacy and timestamped attach select ROT only", () =>
{
    Assert(AttachmentRequest.Parse(["attach", "123"]).Strategy == AttachmentStrategy.Rot);
    Assert(AttachmentRequest.Parse(["attach", "123", timestamp]).StartedUtc == started);
});
Check("explicit risk flag selects versioned activation", () =>
    Assert(AttachmentRequest.Parse(["activate", "123", timestamp, allow]).Strategy == AttachmentStrategy.LocalServerActivation));
Check("activation rejects missing consent and stale-uncheckable input", () =>
{
    Reject("ACTIVATION_AUTHORIZATION_REQUIRED", () => AttachmentRequest.Parse(["activate", "123", timestamp]));
    Reject("ACTIVATION_AUTHORIZATION_REQUIRED", () => AttachmentRequest.Parse(["activate", "123", "invalid", allow]));
});
Check("no fallback or Companion runtime route", () =>
    Reject("INVALID_ARGUMENTS", () => AttachmentRequest.Parse(["companion", "123"])));
Check("ROT failure preserves exact diagnostic and owns no absent reference", () =>
{
    var cleanup = new ComCleanupEvidence();
    Reject("ACTIVE_OBJECT_UNAVAILABLE", () => Attachment.OwnResult(AttachmentStrategy.Rot,
        unchecked((int)0x800401E3), null, cleanup), unchecked((int)0x800401E3));
    Assert(cleanup.ReferencesAcquired == 0 && cleanup.OwnedReferenceScopesReleased == 0 && cleanup.Errors.Count == 0);
});
Check("valid owner passes; null and invalid window handles fail", () =>
{
    SelectedProcess.VerifyIdentity(expected, expected, 10, 20);
    Reject("PROCESS_IDENTITY_UNVERIFIED", () => SelectedProcess.VerifyIdentity(expected, expected, 0, 20));
    Reject("PROCESS_IDENTITY_UNVERIFIED", () => SelectedProcess.VerifyIdentity(expected, expected, 10, 0));
});
Check("wrong PID, executable and Windows session fail", () =>
{
    foreach (ProcessSnapshot wrong in new[] { expected with { Id = 456 }, expected with { Path = @"C:\Other\CorelDRW.exe" }, expected with { Session = 2 } })
        Reject("PROCESS_IDENTITY_UNVERIFIED", () => SelectedProcess.VerifyIdentity(expected, wrong, 10, 20));
});
Check("creation time detects reused PID", () =>
    Reject("PROCESS_IDENTITY_UNVERIFIED", () => SelectedProcess.VerifyIdentity(expected, expected with { StartedUtc = started.AddSeconds(1) }, 10, 20)));
Check("SID, elevation, integrity and architecture mismatches fail closed", () =>
{
    foreach (ProcessSnapshot wrong in new[]
    {
        expected with { UserSid = "other" }, expected with { Elevated = true },
        expected with { Integrity = "test-high" }, expected with { Architecture = "x86" }
    })
        Reject("PROCESS_CONTEXT_MISMATCH", () => ProcessSnapshot.RequireSameContext(expected, wrong));
});
Check("activation process census rejects a new process or vanished target", () =>
{
    Attachment.VerifyActivationSnapshot([selected], [selected], selected);
    Reject("UNEXPECTED_CORELDRAW_PROCESS", () => Attachment.VerifyActivationSnapshot([selected], [selected, new(456, started)], selected));
    Reject("UNEXPECTED_CORELDRAW_PROCESS", () => Attachment.VerifyActivationSnapshot([selected], [selected with { StartedUtc = started.AddSeconds(1) }], selected));
    Reject("STALE_PROCESS_SNAPSHOT", () => Attachment.VerifyActivationSnapshot([selected], [], selected));
});
Check("activation rejections release only the acquired reference", () =>
{
    var candidate = new object();
    var cleanup = new ComCleanupEvidence();
    Reject("UNEXPECTED_CORELDRAW_PROCESS", () => Attachment.ValidateActivationAttempt(0, candidate, [selected], selected,
        () => [selected, new(456, started)], cleanup, value => Assert(ReferenceEquals(value, candidate)), _ => { }));
    Assert(cleanup.ReferencesAcquired == 1 && cleanup.OwnedReferenceScopesReleased == 1 && cleanup.AllOwnedScopesReleased);
});
Check("successful acquisition and graceful disposal release exactly once", () =>
{
    var candidate = new object();
    var cleanup = new ComCleanupEvidence();
    var reference = Attachment.ValidateActivationAttempt(0, candidate, [selected], selected, () => [selected],
        cleanup, value => Assert(ReferenceEquals(value, candidate)), _ => { });
    Assert(ReferenceEquals(reference.Value, candidate) && cleanup.OwnedReferenceScopesReleased == 0);
    using (reference) { }
    reference.Dispose();
    Assert(cleanup.ReferencesAcquired == 1 && cleanup.OwnedReferenceScopesReleased == 1 && cleanup.AllOwnedScopesReleased);
});
Check("ownership rejects access and cleanup from another thread", () =>
{
    int released = 0;
    using var reference = new OwnedReference<object>(new(), _ => released++);
    bool deniedAccess = false;
    bool deniedCleanup = false;
    var thread = new Thread(() =>
    {
        try { _ = reference.Value; }
        catch (InvalidOperationException) { deniedAccess = true; }
        try { reference.Dispose(); }
        catch (InvalidOperationException) { deniedCleanup = true; }
    });
    thread.Start();
    thread.Join();
    Assert(deniedAccess && deniedCleanup && released == 0);
});
Check("empty collections and unimplemented capabilities do not imply support", () =>
{
    Dictionary<string, string> capabilities = CorelReader.Capabilities(false, false);
    Assert(capabilities["pageEnumeration"] == "unknown" && capabilities["layerEnumeration"] == "unknown");
    Assert(capabilities["rectangleCreation"] == "unknown" && capabilities["companionAttachmentInProbe"] == "unsupported");
});

Version expectedBuild = Version.Parse(Installation.LabBuild);
foreach ((string name, string raw) in new[]
{
    ("bare", "23.5.0.506"),
    ("observed display format (CONNECTED_VERSION_MISMATCH regression)", "Version 23.5.0.506"),
    ("lowercase prefix", "version 23.5.0.506"),
    ("outer whitespace", " \tVersion 23.5.0.506\r\n")
})
{
    Check($"application version accepts {name}", () =>
    {
        CorelVersionEvidence? diagnostics = null;
        Assert(CorelVersion.RequireExpected(raw, expectedBuild, value => diagnostics = value) == expectedBuild);
        Assert(diagnostics == new CorelVersionEvidence(raw, "23.5.0.506", "23.5.0.506"));
    });
}

foreach ((string name, string? raw) in new (string, string?)[]
{
    ("empty", ""), ("null", null), ("whitespace only", " \t"),
    ("missing component", "23.5.506"), ("additional component", "23.5.0.506.1"), ("empty component", "23.5..506"),
    ("negative component", "23.-5.0.506"), ("signed positive component", "23.+5.0.506"),
    ("nonnumeric component", "23.five.0.506"), ("unexpected text", "23.5.0.506 beta"),
    ("two version strings", "Version 23.5.0.506 23.5.0.507"), ("unsupported prefix", "Build 23.5.0.506"),
    ("internal whitespace", "23. 5.0.506"), ("integer overflow", "23.5.0.2147483648")
})
{
    Check($"application version rejects {name}", () =>
    {
        CorelVersionEvidence? diagnostics = null;
        Reject("INVALID_APPLICATION_VERSION", () => CorelVersion.RequireExpected(raw, expectedBuild, value => diagnostics = value));
        Assert(diagnostics == new CorelVersionEvidence(raw, null, "23.5.0.506"));
    });
}

Check("valid but different build is rejected with raw and parsed diagnostics", () =>
{
    CorelVersionEvidence? diagnostics = null;
    Reject("CONNECTED_VERSION_MISMATCH",
        () => CorelVersion.RequireExpected("Version 23.5.0.507", expectedBuild, value => diagnostics = value));
    Assert(diagnostics == new CorelVersionEvidence("Version 23.5.0.507", "23.5.0.507", "23.5.0.506"));
});

Check("pushes no COM references before initialization", () =>
{
    var session = new SessionEvidence();
    Assert(session.Outcome == "FAILED" && !session.DisconnectedNormally && !session.Sta.WorkerExitedNormally);
    Assert(session.Cleanup.ReferencesAcquired == 0 && session.Cleanup.OwnedReferenceScopesReleased == 0);
});
Check("successful scopes unwind in order on the STA and COM shuts down", () =>
{
    var session = new SessionEvidence();
    var released = new List<string>();
    StaProbe.Run(pump =>
    {
        using var root = session.Cleanup.Track(new object(), "application", _ => Mark("application"));
        using var window = session.Cleanup.Track(new object(), "window", _ => Mark("window"));
        return 0;

        void Mark(string scope)
        {
            Assert(Windows.GetCurrentThreadId() == pump.StaThreadId);
            released.Add(scope);
        }
    }, session.Sta);
    Assert(released.SequenceEqual(new[] { "window", "application" }));
    AssertCleanup(session, 2);
});
Check("partial initialization releases the root and shuts down the STA", () =>
{
    var session = new SessionEvidence();
    Reject("NULL_COM_REFERENCE", () => StaProbe.Run<int>(_ =>
    {
        using var root = session.Cleanup.Track(new object(), "application", _ => { });
        using var missing = session.Cleanup.Own<object>(null, "window");
        return 0;
    }, session.Sta));
    AssertCleanup(session, 1);
});
Check("version mismatch releases owned scopes and retains the primary error", () =>
{
    var session = new SessionEvidence();
    Reject("CONNECTED_VERSION_MISMATCH", () => StaProbe.Run<int>(_ =>
    {
        using var root = session.Cleanup.Track(new object(), "application", _ => { });
        using var window = session.Cleanup.Track(new object(), "window", _ => { });
        CorelVersion.RequireExpected("Version 23.5.0.507", expectedBuild, _ => { });
        throw new InvalidOperationException("Enumeration must not be reached.");
    }, session.Sta));
    AssertCleanup(session, 2);
});
Check("enumeration failure unwinds collection scopes and exits the STA", () =>
{
    var session = new SessionEvidence();
    Reject("FIXTURE_ENUMERATION_FAILURE", () => StaProbe.Run<int>(_ =>
    {
        using var root = session.Cleanup.Track(new object(), "application", _ => { });
        using var documents = session.Cleanup.Track(new object(), "documents", _ => { });
        using var pages = session.Cleanup.Track(new object(), "pages", _ => { });
        throw new ProbeException("FIXTURE_ENUMERATION_FAILURE", "Simulated enumeration error.");
    }, session.Sta));
    AssertCleanup(session, 3);
});
Check("cleanup failure is reported without masking enumeration failure or stopping other releases", () =>
{
    var session = new SessionEvidence();
    Reject("FIXTURE_ENUMERATION_FAILURE", () => StaProbe.Run<int>(_ =>
    {
        using var root = session.Cleanup.Track(new object(), "application", _ => { });
        using var pages = session.Cleanup.Track(new object(), "pages", _ => throw new InvalidOperationException());
        throw new ProbeException("FIXTURE_ENUMERATION_FAILURE", "Simulated enumeration error.");
    }, session.Sta));
    Assert(session.Sta.WorkerExitedNormally && !session.DisconnectedNormally);
    Assert(session.Cleanup.ReferencesAcquired == 2 && session.Cleanup.OwnedReferenceScopesReleased == 1);
    Assert(session.Cleanup.Errors.Count == 1 && session.Cleanup.Errors[0].Scope == "pages");
    Reject("COM_CLEANUP_INCOMPLETE", session.Cleanup.RequireComplete);
});

foreach ((MeasureUnit unit, double factor) in new[]
{
    (MeasureUnit.Mm, 1d), (MeasureUnit.In, 25.4), (MeasureUnit.Pt, 25.4 / 72)
})
{
    Check($"rectangle offsets and round trips in {unit}", () =>
    {
        var fixture = RectangleGeometry.Fixture;
        Bounds native = RectangleUnits.ToNative(fixture, unit, -5, 9);
        var converted = new Bounds((native.Left + 5) * factor, (native.Bottom - 9) * factor,
            (native.Right + 5) * factor, (native.Top - 9) * factor);
        Assert(Math.Abs(native.Left - (20 / factor - 5)) < 1e-12);
        Assert(fixture.Bounds.WithinTolerance(converted) && Math.Abs(converted.Height - 25) < 1e-12);
    });
}
Check("independent edges must each satisfy 0.01 mm tolerance", () =>
{
    var bounds = new Bounds(0, 0, 40, 25);
    Assert(bounds.WithinTolerance(bounds with { Left = 0.01 }));
    Assert(!bounds.WithinTolerance(bounds with { Top = 25.011 }));
    Assert(!bounds.WithinTolerance(bounds with { Right = double.NaN }));
});
Check("geometry rejects non-finite, zero, negative and collapsed dimensions", () =>
{
    foreach (RectangleGeometry bad in new RectangleGeometry[]
    {
        new(double.NaN, 0, 1, 1), new(0, double.NegativeInfinity, 1, 1),
        new(0, 0, 0, 1), new(0, 0, 1, -1), new(double.MaxValue, 0, double.MaxValue, 1),
        new(double.MaxValue, 0, 1, 1)
    })
        Reject("INVALID_GEOMETRY", bad.Validate);
});
Check("disposable dispatch demands authorization, ownership, ancestry and matching native identity", () =>
{
    var registry = new ArtworkRegistry();
    ArtworkTarget owned = Issue(registry);
    int dispatches = 0;
    void Dispatch(bool approved, ArtworkTarget target, nint nativeLayer = 3) =>
        registry.Dispatch(approved, target, RectangleGeometry.Fixture, 1, 2, nativeLayer, () => dispatches++);
    Reject("MUTATION_DENIED", () => Dispatch(false, owned));
    Reject("DOCUMENT_NOT_OWNED", () => Dispatch(true, Issue(registry, owned: false)));
    ArtworkTarget other = Issue(registry);
    Reject("TARGET_OWNERSHIP_MISMATCH", () => Dispatch(true, owned with { Page = other.Page }));
    Reject("TARGET_OWNERSHIP_MISMATCH", () => Dispatch(true, owned with { Layer = other.Layer }));
    Reject("TARGET_OWNERSHIP_MISMATCH", () => Dispatch(true, owned, 99));
    Assert(dispatches == 0);
    Dispatch(true, owned);
    Assert(dispatches == 1);
});
Check("retired real registry entries and expired generations do not dispatch", () =>
{
    var registry = new ArtworkRegistry();
    ArtworkTarget first = Issue(registry);
    registry.AdvanceGeneration();
    void Dispatch(ArtworkTarget target) => registry.Dispatch(true, target, RectangleGeometry.Fixture, 1, 2, 3,
        () => throw new InvalidOperationException("Unexpected dispatch."));
    Reject("STALE_SESSION", () => Dispatch(first));
    foreach (var (kind, code) in new[]
    {
        (ArtworkKind.Document, "STALE_DOCUMENT_HANDLE"), (ArtworkKind.Page, "STALE_PAGE_HANDLE"),
        (ArtworkKind.Layer, "STALE_LAYER_HANDLE")
    })
    {
        ArtworkTarget target = Issue(registry);
        registry.RequireTarget(true, target, RectangleGeometry.Fixture, 1, 2, 3);
        registry.Retire(kind == ArtworkKind.Document ? target.Document : kind == ArtworkKind.Page ? target.Page : target.Layer);
        Reject(code, () => Dispatch(target));
    }
});
Check("dispatch, response and four operation outcomes stay distinct", () =>
{
    var attempt = new MutationEvidence();
    Assert(attempt.Outcome == "NOT_DISPATCHED" && !attempt.Dispatched && attempt.Response == "NONE");
    Reject("MUTATION_STATE_INVALID", () => attempt.Verify(true));
    attempt.Begin();
    Assert(attempt.Outcome == "UNKNOWN" && attempt.Dispatched && attempt.Response == "NONE");
    attempt.Returned();
    attempt.Verify(false);
    Assert(attempt.Outcome == "FAILED" && attempt.Response == "RETURNED");
    var success = new MutationEvidence();
    success.Begin();
    success.Returned();
    success.Verify(true);
    Assert(success.Outcome == "SUCCEEDED" && !success.ReconciliationRequired);
});
Check("unknown transport outcome requires inspection and cannot replay", () =>
{
    var attempt = new MutationEvidence();
    attempt.Begin();
    Reject("MUTATION_REPLAY_DENIED", attempt.Begin);
    attempt.Observe([101]);
    Assert(attempt.Outcome == "UNKNOWN" && attempt.ReconciliationRequired && attempt.ReconciliationInventory!.SequenceEqual(new[] { 101 }));
    Reject("MUTATION_REPLAY_DENIED", attempt.Begin);
});
Check("a cleanup failure is independent of a verified rectangle", () =>
{
    var result = new RectangleCaseEvidence(MeasureUnit.Mm);
    result.Operation.Begin();
    result.Operation.Returned();
    result.Operation.Verify(true);
    result.Cleanup = "FAILED_OR_UNCONFIRMED";
    Assert(result.Operation.Outcome == "SUCCEEDED" && result.Cleanup != "CONFIRMED");
});

Check("COM identity uses IUnknown, not distinct interface addresses", () => StaProbe.Run(_ =>
{
    var value = new IdentityFixture();
    nint first = Marshal.GetComInterfaceForObject<IdentityFixture, IIdentityFixtureOne>(value);
    try
    {
        nint second = Marshal.GetComInterfaceForObject<IdentityFixture, IIdentityFixtureTwo>(value);
        try
        {
            var tally = new ComIdentityTally();
            Assert(first != second && ComIdentity.SameInterfaces(first, second, tally));
            Assert(tally.Acquired == 2 && tally.Released == 2);
        }
        finally { Marshal.Release(second); }
    }
    finally { Marshal.Release(first); }
    return 0;
}));
Check("canonical identity is stable during repeated retrieval and keeps distinct objects apart", () => StaProbe.Run(_ =>
{
    var normal = new IdentityFixture();
    var master = new IdentityFixture();
    var tally = new ComIdentityTally();
    Assert(ComIdentity.ReadWhileAlive(normal, tally) == ComIdentity.ReadWhileAlive(normal, tally));
    Assert(ComIdentity.Same(normal, normal, tally) && !ComIdentity.Same(normal, master, tally));
    Assert(tally.Acquired == 6 && tally.Released == 6);
    return 0;
}));
Check("disposable close requires the original plus exactly the owned unsaved document", () =>
{
    RectangleProbe.RequireExclusiveDisposable(2, "", [1], [1, 2], [1, 2]);
    Reject("DISPOSABLE_OWNERSHIP_UNVERIFIED", () => RectangleProbe.RequireExclusiveDisposable(1, "", [1], [1, 2], [1, 2]));
    Reject("DISPOSABLE_OWNERSHIP_UNVERIFIED", () => RectangleProbe.RequireExclusiveDisposable(2, @"C:\other.cdr", [1], [1, 2], [1, 2]));
    Reject("DISPOSABLE_OWNERSHIP_UNVERIFIED", () => RectangleProbe.RequireExclusiveDisposable(2, "", [1], [1, 2], [1, 2, 3]));
    Reject("DISPOSABLE_OWNERSHIP_UNVERIFIED", () => RectangleProbe.RequireExclusiveDisposable(2, "", [1], [1, 2], [2]));
});

var goodOwnership = new LayerOwnershipFacts(1, 0, true, 0,
    new(false, false, false, false, false, true), new(1, true, 1),
    new(1, true, 1), new(1, true, 1), new(1, true, 1));
Check("distinct page references need independently corroborated logical ownership", goodOwnership.Require);
Check("master, special and uneditable layers cannot pass normal-layer classification", () =>
{
    LayerClassification good = goodOwnership.Classification;
    foreach (LayerClassification invalid in new[]
    {
        good with { Master = true }, good with { Special = true }, good with { Guides = true },
        good with { Grid = true }, good with { Desktop = true }, good with { Editable = false }
    })
        Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { Classification = invalid }).Require);
});
Check("different owning document defeats matching indexes and reciprocal membership", () =>
{
    PageOwnershipClaim foreign = goodOwnership.LayerPage with { SameOwnedDocument = false };
    Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { LayerPage = foreign }).Require);
    Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { MasterInOwnedDocument = false }).Require);
});
Check("different normal page or master page defeats matching layer and document", () =>
{
    foreach (int index in new[] { 0, 2 })
    {
        Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { LayerPage = goodOwnership.LayerPage with { Index = index } }).Require);
        Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { LayerCollectionPage = goodOwnership.LayerCollectionPage with { Index = index } }).Require);
    }
    Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { MasterIndex = 1 }).Require);
});
Check("missing, duplicate or master membership fails closed", () =>
{
    Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { DocumentCollection = goodOwnership.DocumentCollection with { CanonicalLayerOccurrences = 0 } }).Require);
    Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { LayerCollectionPage = goodOwnership.LayerCollectionPage with { CanonicalLayerOccurrences = 2 } }).Require);
    Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { MasterLayerOccurrences = 1 }).Require);
    Reject("TARGET_OWNERSHIP_MISMATCH", (goodOwnership with { NormalPageCount = 2 }).Require);
});

Check("real COM registers and revokes a message filter on a Windows STA", () => StaProbe.Run(_ =>
{
    var journal = new ComJournal();
    Assert(journal.OnSta(() => journal.FilterInstalled) && journal.PriorFilterRestored && journal.RestoreError is null);
    return 0;
}));
Check("real COM restores the exact previously registered filter", () => StaProbe.Run(_ =>
{
    var original = new StaComMessageFilter(new ComJournal());
    using var outer = ComFilterRegistration.Install(original);
    var journal = new ComJournal();
    journal.OnSta(() => 0);
    Assert(journal.PreviousFilterPresent && journal.PriorFilterRestored);
    nint expectedFilter = Marshal.GetComInterfaceForObject<StaComMessageFilter, IStaComMessageFilter>(original);
    nint replaced = 0;
    try
    {
        Assert(Windows.CoRegisterMessageFilter(expectedFilter, out replaced) == 0 && replaced != 0);
        Assert(ComIdentity.SameInterfaces(expectedFilter, replaced, new ComIdentityTally()));
    }
    finally
    {
        if (replaced != 0) Marshal.Release(replaced);
        Marshal.Release(expectedFilter);
    }
    return 0;
}));
Check("explicit read-only call classification and temporary retry callback", () =>
{
    var journal = new ComJournal();
    Assert(journal.Trace("Documents.Count", ComOperation.ReadOnly, () => journal.DecideRetry(2, 0)) == 200);
    Assert(journal.Calls.Single().Classification == ComOperation.ReadOnly);
    Assert(journal.RetryDecisions.Single().Decision == "SERVERCALL_RETRYLATER");
});
Check("bounded read-only delays and count exhaustion", () =>
{
    var journal = new ComJournal();
    int[] decisions = journal.Trace("Documents.Count", ComOperation.ReadOnly,
        () => new[] { journal.DecideRetry(2, 0), journal.DecideRetry(2, 200), journal.DecideRetry(2, 700), journal.DecideRetry(2, 1700) });
    Assert(decisions.SequenceEqual(new[] { 200, 500, 1000, -1 }) && journal.RetryDecisions[^1].Decision == "COUNT_EXHAUSTED");
});
Check("elapsed read-only window rejects a retry whose delay would exceed three seconds", () =>
{
    var journal = new ComJournal();
    Assert(journal.Trace("Documents.Count", ComOperation.ReadOnly, () => journal.DecideRetry(2, 2850)) == -1);
    Assert(journal.RetryDecisions.Single().Decision == "WINDOW_EXHAUSTED");
});
Check("permanent rejection is never retried even in a read-only scope", () =>
{
    var journal = new ComJournal();
    Assert(journal.Trace("Documents.Count", ComOperation.ReadOnly, () => journal.DecideRetry(1, 0)) == -1);
    Assert(journal.RetryDecisions.Single().Decision == "SERVERCALL_REJECTED");
});
Check("creation, artwork, VBA and GMS mutation classes cannot replay", () =>
{
    var journal = new ComJournal();
    foreach (string member in new[] { "CreateDocument", "CreateRectangle", "RunMacro", "GMS mutation" })
        Assert(journal.Trace(member, ComOperation.Mutation, () => journal.DecideRetry(2, 0)) == -1);
    Assert(journal.RetryDecisions.All(decision => decision.Decision == "OPERATION_NOT_RETRYABLE"));
});
Check("Document.Close cannot replay", () =>
{
    var journal = new ComJournal();
    Assert(journal.Trace("Document.Close", ComOperation.Close, () => journal.DecideRetry(2, 0)) == -1);
    Assert(journal.RetryDecisions.Single().DelayMs == -1);
});
Check("unclassified call and unknown callback type default to no retry", () =>
{
    var journal = new ComJournal();
    Assert(journal.DecideRetry(2, 0) == -1);
    Assert(journal.Trace("unknown", ComOperation.Unclassified, () => journal.DecideRetry(2, 0)) == -1);
    Assert(journal.Trace("Documents.Count", ComOperation.ReadOnly, () => journal.DecideRetry(99, 0)) == -1);
    Assert(journal.RetryDecisions.Count == 3 && journal.RetryDecisions[^1].Decision == "UNKNOWN_REJECTION");
});
Check("a final RPC_E_CALL_REJECTED records the member and does not invent callback evidence", () =>
{
    var journal = new ComJournal();
    try { journal.Trace<int>("Documents.Count", ComOperation.ReadOnly, () => throw new COMException("Fixture", unchecked((int)0x80010001))); }
    catch (COMException) { }
    ComCall recorded = journal.Calls.Single();
    Assert(recorded.Member == "Documents.Count" && recorded.Outcome == "THREW" && recorded.HResult == "0x80010001");
    Assert(recorded.ElapsedMs >= 0 && recorded.DispatchUtc != default && journal.RetryDecisions.Count == 0);
});
Check("returned Close with failed inventory read remains cleanup unconfirmed", () =>
{
    var result = new RectangleCaseEvidence(MeasureUnit.Mm)
    {
        Lifecycle = "CLEANUP_UNCONFIRMED", ClosureOutcome = "RETURNED", CleanupPhase = "post-close-inventory"
    };
    Assert(result.FurtherReconciliationRequired && !result.OriginalInventoryRestored);
    var journal = new ComJournal();
    journal.Trace("Document.Close", ComOperation.Close, () => true);
    try { journal.Trace<int>("Documents.Count", ComOperation.ReadOnly, () => throw new COMException("Fixture", unchecked((int)0x80010001))); }
    catch (COMException) { }
    Assert(journal.Calls[0].Outcome == "RETURNED" && journal.Calls[1].Outcome == "THREW");
});
Check("nonzero inventory cannot grant cross-session document ownership", () =>
{
    RecoveryInventory remaining = DisposableRecovery.CompareWithEmptyBaseline(1);
    Assert(!remaining.BaselineRestored && remaining.Disposition == "CROSS_SESSION_OWNERSHIP_UNCERTAIN");
    Assert(DisposableRecovery.CompareWithEmptyBaseline(0).BaselineRestored);
});
Check("recovery gate blocks unresolved lifecycle, unknown mutation, and stale process identities", () =>
{
    var clear = new RecoveryState(selected.Id, selected.StartedUtc, 0, true, "NOT_CREATED", null, null, null, DateTimeOffset.UtcNow);
    clear.RequireClear(selected);
    foreach (string lifecycle in new[] { "CREATED_AND_OWNED", "MUTATION_DISPATCHED", "CLOSE_REQUESTED", "CLEANUP_UNCONFIRMED", "OWNERSHIP_UNCERTAIN" })
        Reject("RECOVERY_GATE_CLOSED", () => (clear with { Lifecycle = lifecycle }).RequireClear(selected));
    Reject("RECOVERY_GATE_CLOSED", () => (clear with { InventoryCount = 1 }).RequireClear(selected));
    Reject("RECOVERY_GATE_CLOSED", () => (clear with { OperationOutcome = "UNKNOWN" }).RequireClear(selected));
    Reject("RECOVERY_GATE_CLOSED", () => clear.RequireClear(selected with { StartedUtc = selected.StartedUtc.AddSeconds(1) }));
});
Check("persisted recovery gate blocks the next process until the full lifecycle is confirmed", () =>
{
    string temp = Path.Combine(Path.GetTempPath(), "opencode");
    string proofPath = Path.Combine(Directory.Exists(temp) ? temp : Path.GetTempPath(), $"macrovix-recovery-test-{Guid.NewGuid():N}.json");
    try
    {
        DisposableRecovery.CreateProof(proofPath, selected, DisposableRecovery.CompareWithEmptyBaseline(1));
        Assert(!File.Exists(proofPath));
        DisposableRecovery.CreateProof(proofPath, selected, DisposableRecovery.CompareWithEmptyBaseline(0));
        using (var gate = DisposableRecovery.Open(proofPath, selected))
        {
            var result = new RectangleCaseEvidence(MeasureUnit.Mm)
            {
                DocumentCountBefore = 0, DocumentCountWithDisposable = 1,
                Lifecycle = "CLOSE_REQUESTED", ClosureOutcome = "UNKNOWN"
            };
            gate.Transition(result.Lifecycle, result);
        }
        Reject("RECOVERY_GATE_CLOSED", () => DisposableRecovery.Open(proofPath, selected).Dispose());
    }
    finally
    {
        File.Delete(proofPath);
        File.Delete(proofPath + ".lock");
    }
});

byte[] fixtureBytes = File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "fixtures", "MacroVixPhase00.bas"));
VbaFixture pinnedFixture = VbaFixture.Verify(fixtureBytes);
var macroSession = new ArtworkSession(Guid.NewGuid(), 1);
const string labPath = @"C:\Lab\MacroVixPhase00Lab.gms";
var labProject = new VbaCandidate(VbaFixture.Project, VbaFixture.Project, labPath, false, false, false);
Check("VBA fixture verifies exact approved SHA-256 and rejects changed bytes", () =>
{
    Assert(pinnedFixture.Sha256 == VbaFixture.ApprovedHash);
    Reject("VBA_FIXTURE_HASH_MISMATCH", () => VbaFixture.Verify([.. fixtureBytes, 0x0A]));
});
Check("VBA export must match the approved source apart from line endings and trailing whitespace", () =>
{
    pinnedFixture.RequireMatchingExport(System.Text.Encoding.UTF8.GetBytes(pinnedFixture.Source.Replace("\n", "\r\n")));
    pinnedFixture.RequireMatchingExport(System.Text.Encoding.UTF8.GetBytes(pinnedFixture.Source.TrimEnd() + "\r\n"));
    Reject("VBA_EXPORTED_SOURCE_MISMATCH", () => pinnedFixture.RequireMatchingExport(
        System.Text.Encoding.UTF8.GetBytes(pinnedFixture.Source.Replace("End Function", "Debug.Print 1\nEnd Function"))));
});
Check("VBA lab approval requires manually verified exact argument binding", () =>
{
    var approval = new VbaApproval(labPath, new string('0', 64), @"C:\Lab\Export.bas", true,
        VbaFixture.Project, VbaFixture.QualifiedProcedure);
    approval.RequireBinding();
    Reject("VBA_BINDING_UNVERIFIED", (approval with { OperatorVerifiedLoadedProject = false }).RequireBinding);
    Reject("VBA_BINDING_UNVERIFIED", (approval with { VerifiedMacroNameArgument = VbaFixture.Procedure }).RequireBinding);
});
Check("VBA projects are matched exactly by approved name and path and must be clean and unprotected", () =>
{
    Assert(VbaProbe.RequireProject([labProject], labPath) == labProject);
    Assert(!VbaProbe.IsLabCandidate("GlobalMacros", "GlobalMacros", @"C:\Lab\GlobalMacros.gms"));
    foreach (VbaCandidate wrong in new[]
    {
        labProject with { Path = @"C:\Elsewhere\MacroVixPhase00Lab.gms" },
        labProject with { Name = VbaFixture.Project.ToLowerInvariant() },
        labProject with { Dirty = true }, labProject with { Locked = true }, labProject with { PasswordProtected = true }
    })
        Reject("VBA_PROJECT_IDENTITY_MISMATCH", () => VbaProbe.RequireProject([wrong], labPath));
});
Check("missing or colliding VBA project refuses dispatch", () =>
{
    Reject("VBA_PROJECT_MISSING", () => VbaProbe.RequireProject([], labPath));
    var collision = labProject with { Name = "Another", DisplayName = VbaFixture.Project.ToLowerInvariant() };
    Assert(VbaProbe.IsLabCandidate(collision.Name, collision.DisplayName, collision.Path));
    Reject("VBA_PROJECT_AMBIGUOUS", () => VbaProbe.RequireProject([labProject, collision], labPath));
});
Check("VBA procedure requires one exact qualified name", () =>
{
    VbaProbe.RequireProcedure([VbaFixture.QualifiedProcedure]);
    Reject("VBA_PROCEDURE_UNVERIFIED", () => VbaProbe.RequireProcedure([]));
    Reject("VBA_PROCEDURE_UNVERIFIED", () => VbaProbe.RequireProcedure([VbaFixture.Procedure]));
    Reject("VBA_PROCEDURE_UNVERIFIED", () => VbaProbe.RequireProcedure([VbaFixture.QualifiedProcedure, VbaFixture.Procedure]));
});
var sourceApproval = new VbaApproval(
    Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), VbaFixture.ApprovedGmsRelativePath),
    VbaFixture.ApprovedGmsHash, @"C:\Lab\Export.bas", true, VbaFixture.Project, VbaFixture.QualifiedProcedure,
    AllowSourceVerifiedLabBinding: true, OperatorVerifiedNoOtherExecutableCode: true);
Check("VBA source policy verifies the exact approved CRLF export bytes", () =>
{
    byte[] approved = System.Text.Encoding.UTF8.GetBytes(pinnedFixture.Source.Replace("\n", "\r\n"));
    pinnedFixture.RequireApprovedLabExport(approved);
    Reject("VBA_EXPORT_HASH_MISMATCH", () => pinnedFixture.RequireApprovedLabExport(fixtureBytes));
});
Check("VBA source policy requires explicit scope, project review and fixed identities", () =>
{
    var empty = new VbaEvidence(macroSession, pinnedFixture.Sha256) { LabMacroCount = 0 };
    Assert(VbaProbe.RequireCallableBinding(empty, sourceApproval, expectedBuild) == "OPERATOR_REVIEWED_PINNED_SOURCE");
    Reject("VBA_PROCEDURE_UNVERIFIED", () => VbaProbe.RequireCallableBinding(empty,
        sourceApproval with { AllowSourceVerifiedLabBinding = false }, expectedBuild));
    Reject("VBA_SOURCE_BINDING_DENIED", () => VbaProbe.RequireCallableBinding(empty,
        sourceApproval with { OperatorVerifiedNoOtherExecutableCode = false }, expectedBuild));
    Reject("VBA_BINDING_UNVERIFIED", () => VbaProbe.RequireCallableBinding(empty,
        sourceApproval with { OperatorVerifiedLoadedProject = false }, expectedBuild));
    Reject("VBA_BINDING_UNVERIFIED", () => VbaProbe.RequireCallableBinding(empty,
        sourceApproval with { VerifiedModuleNameArgument = "OtherProject" }, expectedBuild));
    Reject("VBA_BINDING_UNVERIFIED", () => VbaProbe.RequireCallableBinding(empty,
        sourceApproval with { VerifiedMacroNameArgument = VbaFixture.Procedure }, expectedBuild));
    Reject("VBA_SOURCE_BINDING_BUILD_MISMATCH", () => VbaProbe.RequireCallableBinding(empty, sourceApproval, new(23, 5, 0, 507)));
});
Check("VBA source policy pins the saved GMS path and both supplied and measured hashes", () =>
{
    sourceApproval.RequireProjectDigest(VbaFixture.ApprovedGmsHash);
    Reject("VBA_PROJECT_HASH_MISMATCH", () => sourceApproval.RequireProjectDigest(new string('0', 64)));
    Reject("VBA_PROJECT_HASH_MISMATCH", () => (sourceApproval with { ProjectSha256 = new string('0', 64) })
        .RequireSourceVerifiedLabApproval(expectedBuild));
    Reject("VBA_PROJECT_IDENTITY_MISMATCH", () => (sourceApproval with { ProjectPath = labPath })
        .RequireSourceVerifiedLabApproval(expectedBuild));
});
Check("VBA source policy refuses unobserved, nonempty unmatched or conflicting native procedure evidence", () =>
{
    var evidence = new VbaEvidence(macroSession, pinnedFixture.Sha256);
    Reject("VBA_PROCEDURE_UNVERIFIED", () => VbaProbe.RequireCallableBinding(evidence, sourceApproval, expectedBuild));
    evidence.LabMacroCount = 1;
    Reject("VBA_PROCEDURE_UNVERIFIED", () => VbaProbe.RequireCallableBinding(evidence, sourceApproval, expectedBuild));
    evidence.Procedures.Add(VbaFixture.QualifiedProcedure);
    Assert(VbaProbe.RequireCallableBinding(evidence, sourceApproval, expectedBuild) == "NATIVE_ENUMERATION");
    evidence.LabMacroCount = 2;
    Reject("VBA_PROCEDURE_UNVERIFIED", () => VbaProbe.RequireCallableBinding(evidence, sourceApproval, expectedBuild));
    evidence.Procedures.Add(VbaFixture.Procedure);
    Reject("VBA_PROCEDURE_UNVERIFIED", () => VbaProbe.RequireCallableBinding(evidence, sourceApproval, expectedBuild));
});
Check("VBA denies missing authorization, stale generation and nonempty inventory", () =>
{
    Reject("VBA_EXECUTION_DENIED", () => VbaProbe.RequireSession(false, macroSession, macroSession, 0));
    Reject("STALE_SESSION", () => VbaProbe.RequireSession(true, macroSession, macroSession with { Generation = 2 }, 0));
    Reject("VBA_DOCUMENT_BASELINE_NOT_EMPTY", () => VbaProbe.RequireSession(true, macroSession, macroSession, 1));
    VbaProbe.RequireSession(true, macroSession, macroSession, 0);
});
Check("simulated VBA return captures type, raw text, elapsed time and exact success", () =>
{
    var result = new VbaEvidence(macroSession, pinnedFixture.Sha256);
    VbaProbe.Invoke(result, () => "MACROVIX_PHASE_00_OK", new ComCleanupEvidence());
    Assert(result.ReturnType == "System.String" && result.ReturnText == "MACROVIX_PHASE_00_OK");
    Assert(result.Operation.Outcome == "SUCCEEDED" && result.Operation.DurationMs >= 0);
});
Check("VBA rejects null, bool and strings that are not the exact sentinel", () =>
{
    foreach (object? value in new object?[] { null, true, "macrovix_phase_00_ok", "MACROVIX_PHASE_00_OK " })
    {
        var result = new VbaEvidence(macroSession, pinnedFixture.Sha256);
        Reject("VBA_UNEXPECTED_RESULT", () => VbaProbe.Invoke(result, () => value, new ComCleanupEvidence()));
        Assert(result.Operation.Outcome == "FAILED" && result.Operation.Response == "RETURNED");
    }
});
Check("VBA COM failure records exact HRESULT and UNKNOWN without replay", () =>
{
    const int rejected = unchecked((int)0x80010001);
    var result = new VbaEvidence(macroSession, pinnedFixture.Sha256);
    int calls = 0;
    try { VbaProbe.Invoke(result, () => { calls++; throw new COMException("Fixture failure", rejected); }, new ComCleanupEvidence()); }
    catch (COMException failure) when (failure.HResult == rejected) { }
    Assert(result.Operation.Outcome == "UNKNOWN" && result.Operation.NativeHResult == "0x80010001");
    Reject("MUTATION_REPLAY_DENIED", () => VbaProbe.Invoke(result, () => { calls++; return null; }, new ComCleanupEvidence()));
    Assert(calls == 1);
});
Check("VBA RunMacro is classified as a mutation and a COM busy callback cannot replay it", () =>
{
    var journal = new ComJournal();
    var result = new VbaEvidence(macroSession, pinnedFixture.Sha256);
    VbaProbe.Invoke(result, () => journal.Trace("GMSManager.RunMacro", ComOperation.Mutation, () =>
    {
        Assert(journal.DecideRetry(2, 0) == -1);
        return (object)VbaFixture.Marker;
    }), new ComCleanupEvidence());
    Assert(journal.Calls.Single().Classification == ComOperation.Mutation);
    Assert(journal.RetryDecisions.Single().Decision == "OPERATION_NOT_RETRYABLE");
});
Check("simulated VBA invocation releases failed-session scopes on the STA", () =>
{
    var session = new SessionEvidence();
    Reject("VBA_UNEXPECTED_RESULT", () => StaProbe.Run(_ =>
    {
        using var manager = session.Cleanup.Track(new object(), "gms-manager", _ => { });
        using var project = session.Cleanup.Track(new object(), "gms-project", _ => { });
        VbaProbe.Invoke(new(macroSession, pinnedFixture.Sha256), () => false, session.Cleanup);
        return 0;
    }, session.Sta));
    AssertCleanup(session, 2);
});
Check("VBA one-shot approval persists and cannot be replayed after reopening recovery", () =>
{
    string temp = Path.Combine(Path.GetTempPath(), "opencode");
    string proof = Path.Combine(Directory.Exists(temp) ? temp : Path.GetTempPath(), $"macrovix-vba-test-{Guid.NewGuid():N}.json");
    try
    {
        DisposableRecovery.CreateProof(proof, selected, DisposableRecovery.CompareWithEmptyBaseline(0));
        using (var gate = DisposableRecovery.Open(proof, selected))
        {
            gate.BeginVba(Guid.NewGuid());
            gate.CompleteVba();
        }
        using var reopened = DisposableRecovery.Open(proof, selected);
        Reject("MUTATION_REPLAY_DENIED", reopened.RequireUnusedVbaApproval);
    }
    finally
    {
        File.Delete(proof);
        File.Delete(proof + ".lock");
    }
});
Check("VBA pending dispatch closes the recovery gate across probe sessions", () =>
{
    string proof = Path.Combine(Path.GetTempPath(), $"macrovix-vba-pending-{Guid.NewGuid():N}.json");
    try
    {
        DisposableRecovery.CreateProof(proof, selected, DisposableRecovery.CompareWithEmptyBaseline(0));
        using (var gate = DisposableRecovery.Open(proof, selected))
            gate.BeginVba(Guid.NewGuid());
        Reject("RECOVERY_GATE_CLOSED", () => DisposableRecovery.Open(proof, selected).Dispose());
    }
    finally
    {
        File.Delete(proof);
        File.Delete(proof + ".lock");
    }
});

Check("VBIDE metadata is restricted to the exact saved, unprotected lab project", () =>
{
    VbeMetadataProbe.RequireProject(VbaFixture.Project, labPath, 0, true, labPath);
    Reject("VBE_PROJECT_UNVERIFIED", () => VbeMetadataProbe.RequireProject("GlobalMacros", labPath, 0, true, labPath));
    Reject("VBE_PROJECT_UNVERIFIED", () => VbeMetadataProbe.RequireProject(VbaFixture.Project, @"C:\Other\MacroVixPhase00Lab.gms", 0, true, labPath));
    Reject("VBE_PROJECT_UNVERIFIED", () => VbeMetadataProbe.RequireProject(VbaFixture.Project, labPath, 1, true, labPath));
    Reject("VBE_PROJECT_UNVERIFIED", () => VbeMetadataProbe.RequireProject(VbaFixture.Project, labPath, 0, false, labPath));
});

Console.WriteLine($"{passed} non-CorelDRAW policy, COM identity, resilience and VBA fixture checks passed.");

void Check(string name, Action check)
{
    check();
    passed++;
    Console.WriteLine($"PASS {name}");
}

static void Assert(bool condition)
{
    if (!condition) throw new InvalidOperationException("Fixture assertion failed.");
}

static void Reject(string code, Action action, int? hr = null)
{
    try { action(); }
    catch (ProbeException error) when (error.Code == code && (!hr.HasValue || error.HResult == hr))
    {
        return;
    }
    throw new InvalidOperationException($"Expected failure {code}.");
}

static void AssertCleanup(SessionEvidence session, int count)
{
    Assert(session.DisconnectedNormally && session.Sta.WorkerExitedNormally);
    Assert(session.Cleanup.ReferencesAcquired == count && session.Cleanup.OwnedReferenceScopesReleased == count);
    Assert(session.Cleanup.Errors.Count == 0);
}

static ArtworkTarget Issue(ArtworkRegistry registry, bool owned = true)
{
    ArtworkHandle document = registry.Add(ArtworkKind.Document, 1, owned: owned);
    ArtworkHandle page = registry.Add(ArtworkKind.Page, 2, document);
    return new(registry.Session, document, page, registry.Add(ArtworkKind.Layer, 3, page));
}

[ComVisible(true)]
[Guid("D5C0CCAA-4496-4E13-8536-9420F73F0531")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IIdentityFixtureOne { void First(); }

[ComVisible(true)]
[Guid("23DAAFED-7A47-47B6-BEC9-1BA02ACF2DC8")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IIdentityFixtureTwo { void Second(); }

[ComVisible(true)]
[ClassInterface(ClassInterfaceType.None)]
public sealed class IdentityFixture : IIdentityFixtureOne, IIdentityFixtureTwo
{
    public void First() { }
    public void Second() { }
}
