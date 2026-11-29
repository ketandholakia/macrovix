using Corel.Interop.VGCore;

namespace MacroVix.Feasibility;

internal sealed record LayerClassification(bool Master, bool Special, bool Guides, bool Grid, bool Desktop, bool Editable)
{
    internal bool IsEditableNormal => Editable && !Master && !Special && !Guides && !Grid && !Desktop;
}

internal sealed record PageOwnershipClaim(int Index, bool SameOwnedDocument, int CanonicalLayerOccurrences)
{
    internal bool Confirms(int index) => Index == index && SameOwnedDocument && CanonicalLayerOccurrences == 1;
}

internal sealed record LayerOwnershipFacts(int NormalPageCount, int MasterIndex, bool MasterInOwnedDocument, int MasterLayerOccurrences,
    LayerClassification Classification, PageOwnershipClaim Selected, PageOwnershipClaim DocumentCollection,
    PageOwnershipClaim LayerPage, PageOwnershipClaim LayerCollectionPage)
{
    internal void Require()
    {
        // A narrow lab proof: four independent paths to the sole normal page, with the
        // same canonical layer witnessed exactly once on each and excluded from the master.
        int index = Selected.Index;
        if (!Classification.IsEditableNormal || NormalPageCount != 1 || index <= 0 || MasterIndex != 0 ||
            !MasterInOwnedDocument || MasterLayerOccurrences != 0 || !Selected.Confirms(index) ||
            !DocumentCollection.Confirms(index) || !LayerPage.Confirms(index) || !LayerCollectionPage.Confirms(index))
            throw new ProbeException("TARGET_OWNERSHIP_MISMATCH", "Independent document, page and layer ownership evidence did not agree.");
    }
}

internal static class NativeLayerOwnership
{
    internal static LayerClassification Classify(IVGLayer layer) =>
        new(ComJournal.Read("Layer.Master", () => layer.Master), ComJournal.Read("Layer.IsSpecialLayer", () => layer.IsSpecialLayer),
            ComJournal.Read("Layer.IsGuidesLayer", () => layer.IsGuidesLayer), ComJournal.Read("Layer.IsGridLayer", () => layer.IsGridLayer),
            ComJournal.Read("Layer.IsDesktopLayer", () => layer.IsDesktopLayer), ComJournal.Read("Layer.Editable", () => layer.Editable));

    internal static (OwnedReference<Layer> Layer, int Ordinal, LayerOwnershipFacts Facts) Select(
        IVGDocument document, IVGPage page, IVGLayers layers, ComCleanupEvidence cleanup)
    {
        OwnedReference<Layer>? selected = null;
        int ordinal = 0;
        try
        {
            int count = ComJournal.Read("Layers.Count", () => layers.Count);
            RequireBounded(count);
            for (int index = 1; index <= count; index++)
            {
                var candidate = cleanup.Own(ComJournal.Read("Layers.Item", () => layers[index]), "candidate-layer");
                bool retain = false;
                try
                {
                    if (!Classify(candidate.Value).IsEditableNormal)
                        continue;
                    if (selected is not null)
                        throw new ProbeException("AMBIGUOUS_PAGE_LOCAL_LAYER", "The disposable page did not have a unique editable normal layer.");
                    selected = candidate;
                    ordinal = index;
                    retain = true;
                }
                finally { if (!retain) candidate.Dispose(); }
            }
            if (selected is null)
                throw new ProbeException("NO_ELIGIBLE_LAYER", "No editable normal page-local layer was found; the probe will not create one.");
            return (selected, ordinal, Verify(document, page, selected.Value, cleanup));
        }
        catch
        {
            selected?.Dispose();
            throw;
        }
    }

    internal static LayerOwnershipFacts Verify(IVGDocument document, IVGPage page, IVGLayer layer, ComCleanupEvidence cleanup)
    {
        using var pages = cleanup.Own(ComJournal.Read("Document.Pages", () => document.Pages), "ownership-document-pages");
        int normalCount = ComJournal.Read("Pages.Count", () => pages.Value.Count);
        if (normalCount != 1)
            throw new ProbeException("TARGET_OWNERSHIP_MISMATCH", "The corroboration rule is limited to a one-normal-page disposable document.");
        using var normal = cleanup.Own(ComJournal.Read("Pages.Item", () => pages.Value[1]), "ownership-document-page");
        using var master = cleanup.Own(ComJournal.Read("Document.MasterPage", () => document.MasterPage), "ownership-master-page");
        using var masterLayers = cleanup.Own(ComJournal.Read("Page.Layers", () => master.Value.Layers), "ownership-master-layers");
        using var layerPage = cleanup.Own(ComJournal.Read("Layer.Page", () => layer.Page), "ownership-layer-page");
        using var layerCollection = cleanup.Own(ComJournal.Read("Layer.Parent", () => layer.Parent), "ownership-layer-collection");
        using var layerCollectionPage = cleanup.Own(ComJournal.Read("Layers.Parent", () => layerCollection.Value.Parent), "ownership-layer-collection-page");
        var facts = new LayerOwnershipFacts(normalCount, ComJournal.Read("Page.Index", () => master.Value.Index), BelongsTo(master.Value, document, cleanup),
            CountMatches(masterLayers.Value, layer, cleanup), Classify(layer),
            ReadPageClaim(page, document, layer, cleanup), ReadPageClaim(normal.Value, document, layer, cleanup),
            ReadPageClaim(layerPage.Value, document, layer, cleanup), ReadPageClaim(layerCollectionPage.Value, document, layer, cleanup));
        facts.Require();
        return facts;
    }

    internal static PageOwnershipClaim ReadPageClaim(IVGPage page, IVGDocument document, IVGLayer layer, ComCleanupEvidence cleanup)
    {
        using var layers = cleanup.Own(ComJournal.Read("Page.Layers", () => page.Layers), "ownership-page-layers");
        return new(ComJournal.Read("Page.Index", () => page.Index), BelongsTo(page, document, cleanup), CountMatches(layers.Value, layer, cleanup));
    }

    private static bool BelongsTo(IVGPage page, IVGDocument document, ComCleanupEvidence cleanup)
    {
        using var pages = cleanup.Own(ComJournal.Read("Page.Parent", () => page.Parent), "ownership-page-parent");
        using var parent = cleanup.Own(ComJournal.Read("Pages.Parent", () => pages.Value.Parent), "ownership-document-parent");
        return ComIdentity.Same(document, parent.Value);
    }

    private static int CountMatches(IVGLayers layers, IVGLayer layer, ComCleanupEvidence cleanup)
    {
        int count = ComJournal.Read("Layers.Count", () => layers.Count);
        RequireBounded(count);
        int matches = 0;
        for (int index = 1; index <= count; index++)
        {
            using var candidate = cleanup.Own(ComJournal.Read("Layers.Item", () => layers[index]), "ownership-layer-item");
            if (ComIdentity.Same(layer, candidate.Value))
                matches++;
        }
        return matches;
    }

    private static void RequireBounded(int count)
    {
        if (count is < 0 or > 64)
            throw new ProbeException("IDENTITY_INVENTORY_LIMIT", "Unexpected layer collection size for a disposable diagnostic.");
    }
}
