using Lumina.Data.Files;
using Lumina.Data.Parsing.Layer;
using Sheets = Lumina.Excel.Sheets;

sealed partial class PackJob
{
    sealed class NpcRec
    {
        public long Oid;
        public List<string> Keys = new();
        public string Kind = "none";          // monster | demihuman | eobj | none
        public string ModelId = "";           // m0260 / d1007
        public string BaseId = "";            // b0001 / e0006
        public int Variant;
        public double Scale;
        public uint ModelChara;
        public string Imc = "";
        public int ImcMaterialId, ImcVfxId, ImcAttributeMask;
        public List<string> Mdl = new();
        public string Skeleton = "", Eid = "";
        public SortedSet<string> Pap = new(StringComparer.Ordinal);
        public List<string> ModelVfx = new();
        public List<string> Overlay = new();
        public string Sgb = "";
        public List<(string path, double scale)> SgbVfx = new();
        public string Note = "";
    }

    readonly SortedDictionary<long, NpcRec> npcs = new();

    // Resident paps every model has (XivExport Anim/ProgramAnim.cs ResidentPaps).
    static readonly string[] ResidentNames = { "monster", "demihuman", "idle", "move_a", "move_b", "action", "emote", "facial", "normal", "battle", "mount", "jump" };

    static string KindDir(string modelId) => modelId[0] switch { 'm' => "monster", 'd' => "demihuman", 'c' => "human", _ => throw new ArgumentException(modelId) };

    /// <summary>NPC -> model, skeleton, materials, scale, attach points. BNpcBase (id = the OID the logs show) -> ModelChara
    /// (Type 3 monster mModel bBase, Type 2 demihuman dModel eBase, Variant), scale from BNpcBase (XivExport `bnpc`, README).
    /// Ids from 2,000,000 are event objects: EObj -> ExportedSG .sgb -> avfx (XivExport Vfx/VfxEobj.cs eobj-info).</summary>
    void CollectNpcs()
    {
        var bnpc = data.GetExcelSheet<Sheets.BNpcBase>()!;
        var eobj = data.GetExcelSheet<Sheets.EObj>()!;
        foreach (var (key, oid, src) in npcDefs.OrderBy(d => d.oid))
        {
            if (!npcs.TryGetValue(oid, out var rec)) npcs[oid] = rec = new NpcRec { Oid = oid };
            rec.Keys.Add(key);
        }
        foreach (var rec in npcs.Values)
        {
            var from = $"npc {string.Join("/", rec.Keys)} ({rec.Oid})";
            if (rec.Oid >= 1_000_000) { CollectEobj(rec, eobj, from); continue; }
            var row = bnpc.GetRowOrDefault((uint)rec.Oid);
            if (row is not { } b || !b.ModelChara.IsValid) { problems.Add($"npc {string.Join("/", rec.Keys)} oid {rec.Oid}: no BNpcBase / ModelChara row"); continue; }
            var m = b.ModelChara.Value;
            rec.ModelChara = b.ModelChara.RowId;
            rec.Scale = b.Scale;
            rec.Variant = m.Variant == 0 ? 1 : m.Variant;
            if (m.Type == 3 && m.Model != 0)
            {
                rec.Kind = "monster"; rec.ModelId = $"m{m.Model:D4}"; rec.BaseId = $"b{m.Base:D4}";
                var dir = $"chara/monster/{rec.ModelId}/obj/body/{rec.BaseId}";
                ReadImc(rec, dir, rec.BaseId);
                rec.Mdl.Add($"{dir}/model/{rec.ModelId}{rec.BaseId}.mdl");
            }
            else if (m.Type == 2 && m.Model != 0)
            {
                rec.Kind = "demihuman"; rec.ModelId = $"d{m.Model:D4}"; rec.BaseId = $"e{m.Base:D4}";
                var dir = $"chara/demihuman/{rec.ModelId}/obj/equipment/{rec.BaseId}";
                ReadImc(rec, dir, rec.BaseId);
                foreach (var slot in new[] { "met", "top", "glv", "dwn", "sho" })
                {
                    var p = $"{dir}/model/{rec.ModelId}{rec.BaseId}_{slot}.mdl";
                    if (data.FileExists(p)) rec.Mdl.Add(p);
                }
            }
            else if (m.Type == 1 && m.Model != 0)
            {
                // Type 1 = a dressed human (race model c<Model>, built from BNpcCustomize + NpcEquip); no single model file exists.
                rec.Note = $"ModelChara {rec.ModelChara} has type 1 model {m.Model}: a dressed human (race chara/human/c{m.Model:D4}, BNpcCustomize {b.BNpcCustomize.RowId}, NpcEquip {b.NpcEquip.RowId}), no single model file to collect";
                problems.Add($"npc {string.Join("/", rec.Keys)} oid {rec.Oid}: {rec.Note}"); continue;
            }
            else { rec.Note = $"ModelChara {rec.ModelChara} has type {m.Type} model {m.Model}: no collectable model"; problems.Add($"npc {string.Join("/", rec.Keys)} oid {rec.Oid}: {rec.Note}"); continue; }

            foreach (var mdl in rec.Mdl) AddModel(mdl, from, rec.Variant, rec.ImcMaterialId);
            if (rec.Mdl.Count == 0) problems.Add($"npc {string.Join("/", rec.Keys)} oid {rec.Oid}: no model file for {rec.ModelId}{rec.BaseId}");

            var kd = KindDir(rec.ModelId);
            rec.Skeleton = $"chara/{kd}/{rec.ModelId}/skeleton/base/b0001/skl_{rec.ModelId}b0001.sklb";
            rec.Eid = $"chara/{kd}/{rec.ModelId}/skeleton/base/b0001/eid_{rec.ModelId}b0001.eid";   // XivExport Vfx/VfxEid.cs
            if (!Need(rec.Skeleton, from)) rec.Skeleton = "";
            if (!Maybe(rec.Eid, from)) rec.Eid = "";
            foreach (var n in ResidentNames)
            {
                var p = $"chara/{kd}/{rec.ModelId}/animation/a0001/bt_common/resident/{n}.pap";
                if (Maybe(p, from)) rec.Pap.Add(p);
            }
            if (overlayPaps.TryGetValue(rec.Oid, out var overlay))   // ids.toml pap_overlay: collected, then listed in the index
                foreach (var p in overlay) if (Need(p, from + " pap_overlay")) rec.Overlay.Add(N(p));
            if (rec.ImcVfxId != 0)   // effect attached to the model through the imc variant (XivExport MatFacts.cs, Waju model_vfx_index.json)
            {
                var vp = $"chara/{kd}/{rec.ModelId}/obj/{(rec.Kind == "monster" ? "body" : "equipment")}/{rec.BaseId}/vfx/eff/vm{rec.ImcVfxId:D4}.avfx";
                if (Avfx(vp, "model", from)) rec.ModelVfx.Add(vp);
                else problems.Add($"npc {string.Join("/", rec.Keys)}: imc VFX id {rec.ImcVfxId} -> {vp} not in the game");
            }
        }
    }

    void ReadImc(NpcRec rec, string objDir, string last)
    {
        var imcPath = $"{objDir}/{last}.imc";
        if (!Need(imcPath, $"npc {string.Join("/", rec.Keys)}")) return;
        rec.Imc = imcPath;
        var imc = data.GetFile<ImcFile>(imcPath)!;
        var part = imc.GetPart(0);
        var v = rec.Variant <= 0 || rec.Variant > part.Variants.Length ? part.DefaultVariant : part.Variants[rec.Variant - 1];
        rec.ImcMaterialId = v.MaterialId;
        rec.ImcVfxId = v.VfxId;
        rec.ImcAttributeMask = v.AttributeMask;
    }

    void CollectEobj(NpcRec rec, Lumina.Excel.ExcelSheet<Sheets.EObj> eobj, string from)
    {
        rec.Kind = "eobj";
        var row = eobj.GetRowOrDefault((uint)rec.Oid);
        if (row is not { } r) { problems.Add($"npc {string.Join("/", rec.Keys)} oid {rec.Oid}: no EObj row"); return; }
        var sgb = r.SgbPath.ValueNullable?.SgbPath.ToString() ?? "";
        if (sgb == "") { rec.Note = "EObj has no ExportedSG path (no model, no effect)"; problems.Add($"npc {string.Join("/", rec.Keys)} oid {rec.Oid}: {rec.Note}"); return; }
        rec.Sgb = N(sgb);
        if (!Need(rec.Sgb, from)) { rec.Sgb = ""; return; }
        var acc = SgbContent(rec.Sgb, 1);
        if (sgbMissing.Contains(rec.Sgb)) { problems.Add($"npc {rec.Oid}: {rec.Sgb} is not readable as an SGB"); return; }
        foreach (var (path, scale) in acc.VfxScale) { if (Avfx(path, "eobj", rec.Sgb)) rec.SgbVfx.Add((N(path), scale)); }
        foreach (var mdl in acc.Bg) { AddModel(mdl, rec.Sgb); rec.Mdl.Add(N(mdl)); }
        foreach (var sg in acc.Sg) Need(sg, rec.Sgb);
        RegisterRefs(acc, rec.Sgb);
        if (rec.SgbVfx.Count == 0 && rec.Mdl.Count == 0) notes.Add($"eobj {rec.Oid}: its SGB holds no VFX and no model");
    }
}
