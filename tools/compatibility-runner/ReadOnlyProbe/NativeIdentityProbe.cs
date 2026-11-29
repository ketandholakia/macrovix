using System.Runtime.InteropServices;
using Corel.Interop.VGCore;

namespace MacroVix.Feasibility;

internal static class NativeIdentityProbe
{
    internal static NativeIdentityEvidence Run(IVGApplication application, ComCleanupEvidence cleanup,
        Action verifyProcess, Action<string, object> evidence, long started)
    {
        var report = new NativeIdentityEvidence();
        evidence("NativeIdentity", report);
        RectangleProbe.RunDisposable(application, cleanup, verifyProcess, started, report, (document, _) =>
        {
            using var walk = new IdentityWalk(cleanup, report);
            walk.Read(document);
        });
        return report;
    }

    private sealed class IdentityWalk(ComCleanupEvidence cleanup, NativeIdentityEvidence report) : IDisposable
    {
        private readonly List<IDisposable> references = [];
        private readonly Dictionary<nint, string> identities = [];
        private readonly Dictionary<string, (IVGPage Page, PageIdentityEvidence Evidence)> pagePaths = new();
        private readonly Dictionary<string, (IVGLayer Layer, LayerIdentityEvidence Evidence)> layerPaths = new();
        private readonly List<IVGPage> normalPages = [];
        private IVGPage? master;
        private IVGDocument? ownedDocument;

        internal void Read(IVGDocument document)
        {
            ownedDocument = document;
            report.DocumentIdentity = Tag(document);
            report.DocumentUnit = document.Unit.ToString();
            IVGPages pages = Hold(document.Pages, "Document.Pages")!;
            int count = pages.Count;
            RequireBounded(count);
            for (int ordinal = 1; ordinal <= count; ordinal++)
                normalPages.Add(Hold(pages[ordinal], $"Document.Pages[{ordinal}]")!);
            master = Optional("Document.MasterPage", () => document.MasterPage);
            for (int index = 0; index < normalPages.Count; index++)
                RecordPage($"Document.Pages[{index + 1}]", index + 1, normalPages[index]);
            if (master is not null)
                RecordPage("Document.MasterPage", null, master);
            AddPage("Document.Pages[0]", 0, () => pages[0]);
            if (normalPages.Count == 0)
                return;
            IVGPage normal = normalPages[0];
            AddPage("Document.Pages[1] repeated", 1, () => pages[1]);
            ReadLayers("normal.Layers", () => normal.Layers);
            ReadLayers("normal.AllLayers", () => normal.AllLayers);
            if (Optional("normal.ActiveLayer", () => normal.ActiveLayer) is { } active)
                RecordLayer("normal.ActiveLayer", null, active);
            if (master is not null)
            {
                ReadLayers("master.Layers", () => master.Layers);
                ReadLayers("master.AllLayers", () => master.AllLayers);
            }
            foreach (var (path, value) in layerPaths)
            {
                RecordLayerPages(path, value.Layer, value.Evidence);
                value.Evidence.NormalLayersOccurrences = layerPaths.Count(entry => entry.Key.StartsWith("normal.Layers[", StringComparison.Ordinal) &&
                    ComIdentity.Same(entry.Value.Layer, value.Layer, report.TemporaryIUnknown));
                value.Evidence.MasterLayersOccurrences = layerPaths.Count(entry => entry.Key.StartsWith("master.Layers[", StringComparison.Ordinal) &&
                    ComIdentity.Same(entry.Value.Layer, value.Layer, report.TemporaryIUnknown));
            }
            foreach (var (path, pair) in pagePaths.Where(entry => entry.Key != "Document.Pages[1]"))
            {
                PageIdentityEvidence expected = pagePaths["Document.Pages[1]"].Evidence;
                report.Comparisons.Add(new("Document.Pages[1]", path,
                    ComIdentity.Same(normal, pair.Page, report.TemporaryIUnknown), ReferenceEquals(normal, pair.Page),
                    SameTag(expected.DocumentIdentity, pair.Evidence.DocumentIdentity),
                    pair.Evidence.NativeIndex, pair.Evidence.Classification, pair.Evidence.NormalCollectionOrdinals));
            }
            // Recreate the old filter as evidence only. Never use it as a mutation target here.
            report.HistoricalSelector = report.Layers.FirstOrDefault(layer => layer.Path.StartsWith("normal.Layers[", StringComparison.Ordinal) &&
                !layer.Master && !layer.Special && layer.Editable)?.Path;

            using var candidateLayers = cleanup.Own(normal.Layers, "policy-layers");
            var candidate = NativeLayerOwnership.Select(document, normal, candidateLayers.Value, cleanup);
            using var selectedLayer = candidate.Layer;
            report.VerifiedLayerOrdinal = candidate.Ordinal;
            report.VerifiedLayerIdentity = Tag(selectedLayer.Value);
            report.Ownership = candidate.Facts;
        }

        private void RecordLayerPages(string path, IVGLayer layer, LayerIdentityEvidence info)
        {
            IVGPage? page = AddPage($"{path}.Page", null, () => layer.Page);
            IVGPage? repeated = AddPage($"{path}.Page repeated", null, () => layer.Page);
            if (page is not null && repeated is not null)
                info.PageGetterStable = ComIdentity.Same(page, repeated, report.TemporaryIUnknown);
            if (Optional($"{path}.Parent", () => layer.Parent) is { } collection)
                AddPage($"{path}.Parent.Parent", null, () => collection.Parent);
            if (Optional($"{path}.MasterLayer", () => layer.MasterLayer) is { } masterLayer)
            {
                info.MasterLayerIdentity = Tag(masterLayer);
                AddPage($"{path}.MasterLayer.Page", null, () => masterLayer.Page);
            }
            if (page is not null && Optional($"{path}.Page.Layers", () => page.Layers) is { } localLayers)
            {
                int occurrences = 0;
                int count = localLayers.Count;
                RequireBounded(count);
                for (int i = 1; i <= count; i++)
                {
                    using var candidate = cleanup.Own(localLayers[i], "reciprocal-layer");
                    if (ComIdentity.Same(layer, candidate.Value, report.TemporaryIUnknown))
                        occurrences++;
                }
                info.LayerPageLayersOccurrences = occurrences;
            }
        }

        private IVGPage? AddPage(string path, int? ordinal, Func<Page> get)
        {
            IVGPage? page = Optional(path, get);
            if (page is not null)
                RecordPage(path, ordinal, page);
            return page;
        }

        private void RecordPage(string path, int? ordinal, IVGPage page)
        {
            IVGDocument? parent = null;
            if (Optional($"{path}.Parent", () => page.Parent) is { } pages)
                parent = Optional($"{path}.Parent.Parent", () => pages.Parent);
            int[] membership = normalPages.Select((normal, index) => (normal, index))
                .Where(entry => ComIdentity.Same(page, entry.normal, report.TemporaryIUnknown))
                .Select(entry => entry.index + 1).ToArray();
            bool isMaster = master is not null && ComIdentity.Same(page, master, report.TemporaryIUnknown);
            var entry = new PageIdentityEvidence(path, ordinal, page.Index, page.Name, page.SizeWidth, page.SizeHeight, Tag(page),
                parent is null ? null : Tag(parent), parent is not null && ComIdentity.Same(parent, ownedDocument!, report.TemporaryIUnknown),
                isMaster ? "Master" : membership.Length > 0 ? "Normal" : "Uncorroborated", membership);
            pagePaths.Add(path, (page, entry));
            report.Pages.Add(entry);
        }

        private void ReadLayers(string path, Func<Layers> get)
        {
            if (Optional(path, get) is not { } layers)
                return;
            int count = layers.Count;
            RequireBounded(count);
            for (int index = 1; index <= count; index++)
            {
                string itemPath = $"{path}[{index}]";
                if (Optional(itemPath, () => layers[index]) is { } layer)
                    RecordLayer(itemPath, index, layer);
            }
        }

        private void RecordLayer(string path, int? position, IVGLayer layer)
        {
            int? shapes = Optional($"{path}.Shapes", () => layer.Shapes)?.Count;
            var entry = new LayerIdentityEvidence(path, position, layer.Index, layer.Name, Tag(layer), layer.Master,
                layer.IsSpecialLayer, layer.IsGuidesLayer, layer.IsGridLayer, layer.IsDesktopLayer,
                layer.Editable, layer.Visible, layer.Printable, shapes);
            layerPaths.Add(path, (layer, entry));
            report.Layers.Add(entry);
        }

        private T? Optional<T>(string scope, Func<T> get) where T : class
        {
            try
            {
                T? value = Hold(get(), scope);
                if (value is null)
                    report.GetterErrors.Add(new(scope, "NULL", null));
                return value;
            }
            catch (COMException failure)
            {
                report.GetterErrors.Add(new(scope, failure.GetType().Name, $"0x{failure.HResult:X8}"));
                return null;
            }
        }

        private T? Hold<T>(T? value, string scope) where T : class
        {
            if (value is null)
                return null;
            var reference = cleanup.Own(value, scope);
            references.Add(reference);
            return reference.Value;
        }

        private string Tag(object instance)
        {
            nint key = ComIdentity.ReadWhileAlive(instance, report.TemporaryIUnknown);
            if (!identities.TryGetValue(key, out string? tag))
            {
                tag = $"I{identities.Count + 1:D2}";
                identities.Add(key, tag);
            }
            return tag;
        }

        private static bool? SameTag(string? first, string? second) =>
            first is null || second is null ? null : first == second;

        private static void RequireBounded(int count)
        {
            if (count is < 0 or > 64)
                throw new ProbeException("IDENTITY_INVENTORY_LIMIT", "Unexpected collection size for a disposable diagnostic.");
        }

        public void Dispose()
        {
            identities.Clear();
            for (int index = references.Count - 1; index >= 0; index--)
                references[index].Dispose();
        }
    }
}

internal sealed class NativeIdentityEvidence : DisposableDocumentEvidence
{
    public Guid DiagnosticId { get; } = Guid.NewGuid();
    public string? DocumentIdentity { get; set; }
    public string? DocumentUnit { get; set; }
    public string? HistoricalSelector { get; set; }
    public int? VerifiedLayerOrdinal { get; set; }
    public string? VerifiedLayerIdentity { get; set; }
    public LayerOwnershipFacts? Ownership { get; set; }
    public ComIdentityTally TemporaryIUnknown { get; } = new();
    public List<PageIdentityEvidence> Pages { get; } = [];
    public List<LayerIdentityEvidence> Layers { get; } = [];
    public List<PageIdentityComparison> Comparisons { get; } = [];
    public List<IdentityGetterError> GetterErrors { get; } = [];
}

internal sealed record PageIdentityEvidence(string Path, int? CollectionOrdinal, int NativeIndex, string Name,
    double Width, double Height, string Identity, string? DocumentIdentity, bool OwnedDocument, string Classification, int[] NormalCollectionOrdinals);
internal sealed record PageIdentityComparison(string Left, string Right, bool SameIUnknown, bool SameManagedReference,
    bool? SameDocument, int RightPageIndex, string RightClassification, int[] RightNormalCollectionOrdinals);
internal sealed record IdentityGetterError(string Path, string Error, string? HResult);

internal sealed record LayerIdentityEvidence(string Path, int? CollectionOrdinal, int NativeIndex, string Name, string Identity,
    bool Master, bool Special, bool Guides, bool Grid, bool Desktop, bool Editable, bool Visible, bool Printable, int? ShapeCount)
{
    public bool? PageGetterStable { get; set; }
    public string? MasterLayerIdentity { get; set; }
    public int NormalLayersOccurrences { get; set; }
    public int MasterLayersOccurrences { get; set; }
    public int? LayerPageLayersOccurrences { get; set; }
}
