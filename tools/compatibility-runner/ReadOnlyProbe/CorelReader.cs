using Corel.Interop.VGCore;

namespace MacroVix.Feasibility;

internal static class CorelReader
{
    internal static object Read(Installation installation, SelectedProcess process, AttachmentStrategy strategy,
        PumpEvidence pump, Action<string> setStage, Action<string, object> evidence, ComCleanupEvidence cleanup,
        MeasureUnit? rectangleUnit, bool inspectIdentity, bool reconcile, DisposableRecovery? recovery, VbaRequest? vba, long started)
    {
        string name;
        Version version;
        int hwnd;
        uint windowOwnerPid;
        List<DocumentEvidence>? documents = null;
        RectangleCaseEvidence? rectangle = null;
        NativeIdentityEvidence? identity = null;
        VbaEvidence? vbaEvidence = null;

        using (var root = Attachment.Acquire(installation, process, strategy, setStage, evidence, cleanup))
        {
            setStage("process-identity");
            if (root.Value is not IVGApplication application)
                throw new ProbeException("UNSUPPORTED_INTERFACE", "The active object does not expose the installed application interface.");
            using (var window = cleanup.Own(ComJournal.Read("Application.AppWindow", () => application.AppWindow), "application-window"))
            {
                hwnd = ComJournal.Read("AppWindow.Handle", () => window.Value.Handle);
                evidence("ApplicationWindowHandle", hwnd);
                // The installed automation interface exposes a 32-bit HWND; USER handles are interoperable across bitness.
                process.VerifyWindow(new IntPtr(hwnd), owner => evidence("WindowOwnerPid", owner));
            }

            setStage("application-metadata");
            version = CorelVersion.RequireExpected(ComJournal.Read("Application.Version", () => application.Version), Version.Parse(Installation.LabBuild),
                versionEvidence => evidence("ApplicationVersion", versionEvidence));
            name = ComJournal.Read("Application.Name", () => application.Name);

            if (rectangleUnit is MeasureUnit unit)
            {
                setStage("authorized-disposable-rectangle");
                rectangle = RectangleProbe.Run(application, unit, cleanup, () => process.VerifyWindow(new IntPtr(hwnd)),
                    evidence, started, recovery!);
            }
            else if (reconcile)
            {
                setStage("read-only-recovery-inventory");
                using var inventory = cleanup.Own(ComJournal.Read("Application.Documents", () => application.Documents), "recovery-inventory");
                int count = ComJournal.Read("Documents.Count", () => inventory.Value.Count);
                for (int index = 1; index <= count; index++)
                {
                    using var entry = cleanup.Own(ComJournal.Read("Documents.Item", () => inventory.Value[index]), "recovery-document");
                }
                if (ComJournal.Read("Documents.Count", () => inventory.Value.Count) != count)
                    throw new ProbeException("INVENTORY_CHANGED", "The inventory changed during reconciliation.");
                evidence("RecoveryInventory", DisposableRecovery.CompareWithEmptyBaseline(count));
            }
            else if (inspectIdentity)
            {
                setStage("authorized-disposable-identity");
                identity = NativeIdentityProbe.Run(application, cleanup, () => process.VerifyWindow(new IntPtr(hwnd)),
                    evidence, started);
            }
            else if (vba is not null)
            {
                setStage(vba.InspectVbe ? "read-only-vbe-metadata" :
                    vba.Approval is null ? "read-only-gms-inventory" : "authorized-pinned-vba-fixture");
                vbaEvidence = VbaProbe.Run(application, version, vba, recovery, cleanup, () => process.VerifyWindow(new IntPtr(hwnd)), evidence, started);
            }
            else
            {
                setStage("artwork-enumeration");
                documents = ReadDocuments(application, cleanup);
            }
            windowOwnerPid = process.VerifyWindow(new IntPtr(hwnd));
            setStage("release-com-references");
        }

        cleanup.RequireComplete();
        return new
        {
            Application = name,
            Version = version.ToString(4),
            Process = new { SelectedPid = process.Id, WindowOwnerPid = windowOwnerPid, WindowHandle = hwnd, process.SessionId, process.StartedUtc },
            Pump = pump,
            Documents = documents,
            ReferencesReleased = cleanup.OwnedReferenceScopesReleased,
            Disconnected = true,
            Rectangle = rectangle,
            Identity = identity,
            VbaFixture = vbaEvidence,
            Capabilities = rectangle is not null
                ? new Dictionary<string, string>(Capabilities(true, true))
                {
                    ["shapeEnumeration"] = "verified", ["rectangleCreation"] = "verified"
                }
                : Capabilities(identity?.Pages.Count > 0 || documents?.Count > 0,
                    identity?.Layers.Count > 0 || documents?.Exists(document => document.Pages.Count > 0) == true)
        };
    }

    internal static Dictionary<string, string> Capabilities(bool pagesRead, bool layersRead) => new()
    {
        ["installationDiscovery"] = "verified",
        ["readOnlyAttach"] = "verified",
        ["applicationMetadata"] = "verified",
        ["documentEnumeration"] = "verified",
        ["pageEnumeration"] = pagesRead ? "verified" : "unknown",
        ["layerEnumeration"] = layersRead ? "verified" : "unknown",
        ["rectangleCreation"] = "unknown",
        ["vbaExecution"] = "unknown",
        ["gmsVbe"] = "unknown",
        ["userForms"] = "unknown",
        ["debugger"] = "unknown",
        ["recording"] = "unknown",
        ["companion"] = "unknown",
        ["companionAttachmentInProbe"] = "unsupported"
    };

    private static List<DocumentEvidence> ReadDocuments(IVGApplication application, ComCleanupEvidence cleanup)
    {
        // Report only ordinal positions and counts, never names, paths, or artwork.
        using var documents = cleanup.Own(ComJournal.Read("Application.Documents", () => application.Documents), "documents");
        int documentCount = ComJournal.Read("Documents.Count", () => documents.Value.Count);
        var result = new List<DocumentEvidence>();
        for (int documentIndex = 1; documentIndex <= documentCount; documentIndex++)
        {
            using var document = cleanup.Own(ComJournal.Read("Documents.Item", () => documents.Value[documentIndex]), "document");
            using var pages = cleanup.Own(ComJournal.Read("Document.Pages", () => document.Value.Pages), "pages");
            int pageCount = ComJournal.Read("Pages.Count", () => pages.Value.Count);
            var pageResults = new List<PageEvidence>();
            for (int pageIndex = 1; pageIndex <= pageCount; pageIndex++)
            {
                using var page = cleanup.Own(ComJournal.Read("Pages.Item", () => pages.Value[pageIndex]), "page");
                using var layers = cleanup.Own(ComJournal.Read("Page.Layers", () => page.Value.Layers), "layers");
                int layerCount = ComJournal.Read("Layers.Count", () => layers.Value.Count);
                var layerOrdinals = new List<int>();
                for (int layerIndex = 1; layerIndex <= layerCount; layerIndex++)
                {
                    using var layer = cleanup.Own(ComJournal.Read("Layers.Item", () => layers.Value[layerIndex]), "layer");
                    layerOrdinals.Add(layerIndex);
                }
                pageResults.Add(new(pageIndex, layerOrdinals));
            }
            result.Add(new(documentIndex, pageResults));
        }
        return result;
    }

    private sealed record DocumentEvidence(int Ordinal, List<PageEvidence> Pages);
    private sealed record PageEvidence(int Ordinal, List<int> LayerOrdinals);
}
