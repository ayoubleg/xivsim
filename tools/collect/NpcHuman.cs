using System.Text;
using Sheets = Lumina.Excel.Sheets;

// Dressed human NPCs (ModelChara.Type 1): no single model file, a race body + customize + equipment.
//
// Tables read:  BNpcBase (ModelChara, BNpcCustomize, NpcEquip) -> ModelChara (Type 1, Model = race code cNNNN),
//               BNpcCustomize (all 26 columns, kept raw), NpcEquip (10 armour / accessory quads, 2 weapon quads, Dye / Dye2 per slot),
//               Stain (colour of each dye id).
// Path rules (documented in docs/tech/collect.md, "PNJ humains"):
//   - body  chara/human/cNNNN/obj/body/b0001/model/cNNNNb0001_top.mdl ; face .../obj/face/fFFFF/model/cNNNNfFFFF_{fac,iri,etc}.mdl ;
//     hair .../obj/hair/hHHHH/model/cNNNNhHHHH_hir.mdl ; tail / zear sets when the race ships them (BNpcCustomize.ExtraFeature1).
//   - equipment chara/equipment/eSSSS/model/cNNNNeSSSS_{met,top,glv,dwn,sho}.mdl ; accessory chara/accessory/aSSSS/model/cNNNNaSSSS_{ear,nek,wrs,ril,rir}.mdl ;
//     weapon chara/weapon/wSSSS/obj/body/bTTTT/model/wSSSSbTTTT.mdl. NpcEquip quad: set = bits 0-15, variant = next bits (weapons: set, type, variant).
//   - race fallback: the file of the first race of the lineage that ships it; the lineage of a race is read from
//     chara/xls/boneDeformer/human.pbd (parent of each deformer). Rule taken from the public XIViewer project (MIT), character module.
//   - imc: chara/equipment/eSSSS/eSSSS.imc ; entry = variant chunk (0 = default, past the count = default), part = rank of the slot bit
//     (head/ears 0, body/neck 1, hands/wrists 2, legs/ring-right 3, feet/ring-left 4) ; material id selects material/vNNNN.
sealed partial class PackJob
{
    sealed class HumanPart
    {
        public string Slot = "", Kind = "", Mdl = "", Code = "", Source = "", Imc = "", Note = "";
        public int Set = -1, Type = -1, Variant, ImcMaterialId = -1, ImcAttributeMask, ImcVfxId;
        public int Dye, Dye2;
        public long DyeColor = -1, Dye2Color = -1;
    }

    sealed class HumanRec
    {
        public string Race = "";
        public uint Customize, Equip;
        public List<string> Lineage = new();
        public List<(string field, long value)> Raw = new();
        public List<HumanPart> Parts = new();
        public List<string> Skeletons = new(), Pap = new(), PapFallback = new(), FacePap = new(), Open = new();
        public string Eid = "", Atch = "", AttachTypes = "";
    }

    const string AttachTypes = "chara/xls/weapontype/attach.wtd";
    const string HumanPbd = "chara/xls/bonedeformer/human.pbd", HumanCmp = "chara/xls/charamake/human.cmp", HumanEqp = "chara/xls/equipmentparameter/equipmentparameter.eqp";
    static readonly string[] StainTemplates = { "chara/base_material/stainingtemplate.stm", "chara/base_material/stainingtemplate_gud.stm" };
    static readonly string[] HumanPaps = { "idle", "move_a", "move_b" };   // same residents as `collect players` (Players.Residents) ; death is bt_common/pc_contentsaction/ded.pap
    Dictionary<int, int>? pbdParent;
    HashSet<int> pbdKnown = new();

    void LoadPbd()
    {
        if (pbdParent != null) return;
        pbdParent = new();
        if (!Need(HumanPbd, "human npc")) return;
        var d = Bytes(HumanPbd);
        int n = (int)BitConverter.ToUInt32(d, 0);
        int nodes = 4 + 12 * n;
        for (var i = 0; i < n; i++)
        {
            int id = BitConverter.ToUInt16(d, 4 + 12 * i), node = BitConverter.ToUInt16(d, 6 + 12 * i);
            pbdKnown.Add(id);
            int parent = BitConverter.ToUInt16(d, nodes + 8 * node);
            if (parent == 0xFFFF) continue;
            int pdef = BitConverter.ToUInt16(d, nodes + 8 * parent + 6);
            pbdParent[id] = BitConverter.ToUInt16(d, 4 + 12 * pdef);
        }
    }

    List<int> Lineage(int code)
    {
        LoadPbd();
        var l = new List<int> { code };
        while (pbdParent!.TryGetValue(l[^1], out var p) && !l.Contains(p)) l.Add(p);
        return l;
    }

    static string C4(int code) => $"c{code:D4}";

    /// <summary>imc entry of (variant, slot bit). Null when the part is absent. variant past the file's count reads the default chunk.</summary>
    (int mat, int attr, int vfx, bool clamped)? ImcEntry(byte[] d, int bit, int variant)
    {
        int count = BitConverter.ToUInt16(d, 0), mask = BitConverter.ToUInt16(d, 2);
        if ((mask >> bit & 1) == 0) return null;
        int parts = System.Numerics.BitOperations.PopCount((uint)mask), rank = System.Numerics.BitOperations.PopCount((uint)(mask & ((1 << bit) - 1)));
        var clamped = variant > count;
        var v = clamped ? 0 : variant;
        var o = 4 + (v * parts + rank) * 6;
        if (o + 6 > d.Length) return null;
        return (d[o], BitConverter.ToUInt16(d, o + 2) & 0x3FF, d[o + 4], clamped);
    }

    /// <summary>Material of a body piece drawn with another race's skin: the model of c0101 names mt_c0101b0001_*, the skin
    /// of a race that ships its own sits under its own code.</summary>
    void CollectHuman(NpcRec rec, Sheets.BNpcBase b, Sheets.ModelChara m, string from)
    {
        rec.Kind = "human"; rec.ModelChara = b.ModelChara.RowId; rec.Scale = b.Scale;
        var h = rec.Human = new HumanRec { Race = C4(m.Model), Customize = b.BNpcCustomize.RowId, Equip = b.NpcEquip.RowId };
        var code = m.Model;
        h.Lineage = Lineage(code).Select(C4).ToList();
        if (!pbdKnown.Contains(code)) h.Open.Add($"race code {C4(code)} is not in {HumanPbd}: no race lineage, only its own files are looked for");
        var lin = Lineage(code);

        // ---- customize (raw, in column order)
        var cu = data.GetExcelSheet<Sheets.BNpcCustomize>()!.GetRowOrDefault(h.Customize);
        int face = 0, hair = 0, extra1 = 0;
        if (cu is { } c)
        {
            long[] v = { c.Race.RowId, c.Gender, c.BodyType, c.Height, c.Tribe.RowId, c.Face, c.HairStyle, c.HairHighlight, c.SkinColor, c.EyeHeterochromia,
                c.HairColor, c.HairHighlightColor, c.FacialFeature, c.FacialFeatureColor, c.Eyebrows, c.EyeColor, c.EyeShape, c.Nose, c.Jaw, c.Mouth,
                c.LipColor, c.BustOrTone1, c.ExtraFeature1, c.ExtraFeature2OrBust, c.FacePaint, c.FacePaintColor };
            string[] n = { "Race", "Gender", "BodyType", "Height", "Tribe", "Face", "HairStyle", "HairHighlight", "SkinColor", "EyeHeterochromia",
                "HairColor", "HairHighlightColor", "FacialFeature", "FacialFeatureColor", "Eyebrows", "EyeColor", "EyeShape", "Nose", "Jaw", "Mouth",
                "LipColor", "BustOrTone1", "ExtraFeature1", "ExtraFeature2OrBust", "FacePaint", "FacePaintColor" };
            for (var i = 0; i < n.Length; i++) h.Raw.Add((n[i], v[i]));
            face = c.Face; hair = c.HairStyle; extra1 = c.ExtraFeature1;
        }
        else problems.Add($"{from}: no BNpcCustomize row {h.Customize}");

        // ---- body / face / hair (+ tail or ears)
        HumanPart? Human(string slot, string kind, string sub, char letter, int id, string[] suffixes, string src)
        {
            foreach (var cd in lin)
            {
                var found = suffixes.Select(s => $"chara/human/{C4(cd)}/obj/{sub}/{letter}{id:D4}/model/{C4(cd)}{letter}{id:D4}_{s}.mdl").Where(data.FileExists).ToList();
                if (found.Count == 0) continue;
                foreach (var f in found)
                    h.Parts.Add(new HumanPart { Slot = slot, Kind = kind, Mdl = f, Code = C4(cd), Set = id, Source = src, Variant = 1 });
                return h.Parts[^1];
            }
            return null;
        }
        if (Human("body", "body", "body", 'b', 1, new[] { "top" }, "obj/body/b0001 (the game holds the body under the first race of the lineage that ships it)") == null)
            h.Open.Add($"no body model for {C4(code)} or its lineage");
        if (Human("face", "face", "face", 'f', face, new[] { "fac", "iri", "etc" }, "BNpcCustomize.Face") == null)
            h.Open.Add($"no face model f{face:D4} for {C4(code)} or its lineage (BNpcCustomize.Face)");
        if (Human("hair", "hair", "hair", 'h', hair, new[] { "hir" }, "BNpcCustomize.HairStyle") == null)
            h.Open.Add($"no hair model h{hair:D4} for {C4(code)} or its lineage (BNpcCustomize.HairStyle)");
        if (extra1 != 0)
        {
            // ExtraFeature1 is the "tail or ear shape" byte: for races without tail or ears it is just a menu position (Elezen ear length), no set exists
            var t = Human("tail", "tail", "tail", 't', extra1, new[] { "til" }, "BNpcCustomize.ExtraFeature1");
            t ??= Human("ears", "zear", "zear", 'z', extra1, new[] { "zer" }, "BNpcCustomize.ExtraFeature1");
            if (t != null) h.Open.Add($"{t.Kind} set {extra1} was found by using BNpcCustomize.ExtraFeature1 as the set number: that mapping is not read from any table");
        }

        // ---- equipment
        var ne = data.GetExcelSheet<Sheets.NpcEquip>()!.GetRowOrDefault(h.Equip);
        var stains = data.GetExcelSheet<Sheets.Stain>()!;
        if (ne is not { } e) problems.Add($"{from}: no NpcEquip row {h.Equip}");
        else
        {
            (string slot, uint quad, bool acc, string suf, int bit, uint dye, uint dye2)[] slots =
            {
                ("head", e.ModelHead, false, "met", 0, e.DyeHead.RowId, e.Dye2Head.RowId),
                ("body", e.ModelBody, false, "top", 1, e.DyeBody.RowId, e.Dye2Body.RowId),
                ("hands", e.ModelHands, false, "glv", 2, e.DyeHands.RowId, e.Dye2Hands.RowId),
                ("legs", e.ModelLegs, false, "dwn", 3, e.DyeLegs.RowId, e.Dye2Legs.RowId),
                ("feet", e.ModelFeet, false, "sho", 4, e.DyeFeet.RowId, e.Dye2Feet.RowId),
                ("ears", e.ModelEars, true, "ear", 0, e.DyeEars.RowId, e.Dye2Ears.RowId),
                ("neck", e.ModelNeck, true, "nek", 1, e.DyeNeck.RowId, e.Dye2Neck.RowId),
                ("wrists", e.ModelWrists, true, "wrs", 2, e.DyeWrists.RowId, e.Dye2Wrists.RowId),
                ("ring_left", e.ModelLeftRing, true, "ril", 4, e.DyeLeftRing.RowId, e.Dye2LeftRing.RowId),
                ("ring_right", e.ModelRightRing, true, "rir", 3, e.DyeRightRing.RowId, e.Dye2RightRing.RowId),
            };
            long Color(uint id) => id != 0 && stains.GetRowOrDefault(id) is { } s ? s.Color : -1;
            foreach (var (slot, quad, acc, suf, bit, dye, dye2) in slots)
            {
                if (quad == 0) continue;
                int set = (int)(quad & 0xFFFF), variant = (int)(quad >> 16);
                var (dir, letter) = acc ? ("accessory", 'a') : ("equipment", 'e');
                var p = new HumanPart { Slot = slot, Kind = dir, Set = set, Variant = variant, Dye = (int)dye, Dye2 = (int)dye2, DyeColor = Color(dye), Dye2Color = Color(dye2),
                    Source = $"NpcEquip.Model{char.ToUpper(slot[0])}{slot[1..].Replace("_l", "L").Replace("_r", "R")} (set {set}, variant {variant})" };
                foreach (var cd in lin)
                {
                    var path = $"chara/{dir}/{letter}{set:D4}/model/{C4(cd)}{letter}{set:D4}_{suf}.mdl";
                    if (data.FileExists(path)) { p.Mdl = path; p.Code = C4(cd); break; }
                }
                var imcPath = $"chara/{dir}/{letter}{set:D4}/{letter}{set:D4}.imc";
                if (Need(imcPath, from))
                {
                    p.Imc = imcPath;
                    if (ImcEntry(Bytes(imcPath), bit, variant) is { } ie)
                    {
                        p.ImcMaterialId = ie.mat; p.ImcAttributeMask = ie.attr; p.ImcVfxId = ie.vfx;
                        if (ie.clamped) { p.Note = $"variant {variant} is past the imc variant count: the default entry (variant 0) is read"; h.Open.Add($"{slot}: {p.Note}"); }
                    }
                    else h.Open.Add($"{slot}: no imc part for slot bit {bit} in {imcPath}");
                }
                if (p.Mdl == "") { h.Open.Add($"{slot}: no model {letter}{set:D4}_{suf} for {string.Join(", ", lin.Select(C4))}"); p.Note = "no model in the lineage"; }
                h.Parts.Add(p);
            }
            (string slot, ulong quad, uint dye, uint dye2)[] weapons = { ("main_hand", e.ModelMainHand, e.DyeMainHand.RowId, e.Dye2MainHand.RowId), ("off_hand", e.ModelOffHand, e.DyeOffHand.RowId, e.Dye2OffHand.RowId) };
            foreach (var (slot, quad, dye, dye2) in weapons)
            {
                if (quad == 0) continue;
                int set = (int)(quad & 0xFFFF), type = (int)(quad >> 16 & 0xFFFF), variant = (int)(quad >> 32 & 0xFFFF);
                var dir = $"chara/weapon/w{set:D4}/obj/body/b{type:D4}";
                var p = new HumanPart { Slot = slot, Kind = "weapon", Set = set, Type = type, Variant = variant, Dye = (int)dye, Dye2 = (int)dye2, DyeColor = Color(dye), Dye2Color = Color(dye2),
                    Source = $"NpcEquip.Model{(slot == "main_hand" ? "MainHand" : "OffHand")} (set {set}, type {type}, variant {variant})" };
                var mdl = $"{dir}/model/w{set:D4}b{type:D4}.mdl";
                if (data.FileExists(mdl)) { p.Mdl = mdl; p.Code = $"w{set:D4}"; } else { h.Open.Add($"{slot}: no model {mdl}"); p.Note = "no model"; }
                var imcPath = $"{dir}/b{type:D4}.imc";
                if (Need(imcPath, from))
                {
                    p.Imc = imcPath;
                    if (ImcEntry(Bytes(imcPath), 0, variant) is { } ie)
                    {
                        p.ImcMaterialId = ie.mat; p.ImcAttributeMask = ie.attr; p.ImcVfxId = ie.vfx;
                        if (ie.clamped) { p.Note = $"variant {variant} is past the imc variant count: the default entry (variant 0) is read"; h.Open.Add($"{slot}: {p.Note}"); }
                    }
                }
                h.Parts.Add(p);
            }
        }

        // ---- files of every part: model, materials (variant of the imc), textures
        humanLineage = lin;
        foreach (var p in h.Parts)
        {
            if (p.Mdl == "") continue;
            var variant = p.Kind is "body" or "face" or "hair" or "tail" or "zear" ? 1 : Math.Max(p.ImcMaterialId, 1);
            AddModel(p.Mdl, from, variant, p.ImcMaterialId);
            if (p.Imc != "" && p.ImcVfxId != 0) h.Open.Add($"{p.Slot}: imc VFX id {p.ImcVfxId} of {p.Imc} is not followed");
        }

        humanLineage = null;

        // ---- skeletons, attach table, resident animations
        string Sk(string rel) => $"chara/human/{C4(code)}/skeleton/{rel}";
        var baseSk = Sk($"base/b0001/skl_{C4(code)}b0001.sklb");
        if (Need(baseSk, from)) h.Skeletons.Add(baseSk); else h.Open.Add($"no body skeleton {baseSk}");
        foreach (var (kind, id, tag) in new[] { ("face", face, 'f'), ("hair", hair, 'h') })
        {
            var p = Sk($"{kind}/{tag}{id:D4}/skl_{C4(code)}{tag}{id:D4}.sklb");
            if (Maybe(p, from)) h.Skeletons.Add(p);
            else h.Open.Add($"no {kind} skeleton {p}: which skeleton the game gives this {kind} set is not read from any table");
        }
        foreach (var p in h.Parts.Where(p => p.Kind is "tail" or "zear" && p.Mdl != ""))
        {
            var sk = Sk($"{p.Kind}/{(p.Kind == "tail" ? 't' : 'z')}{p.Set:D4}/skl_{C4(code)}{(p.Kind == "tail" ? 't' : 'z')}{p.Set:D4}.sklb");
            if (Need(sk, from)) h.Skeletons.Add(sk); else h.Open.Add($"no {p.Kind} skeleton {sk}");
        }
        foreach (var p in h.Parts.Where(p => p.Kind is "equipment" or "accessory" && p.Mdl != ""))
        {
            // own skeleton of a piece (skirt, cape): chara/<dir>/<set>/skeleton/<slot suffix>/s0001, looked for, listed when it exists
            var letter = p.Kind == "equipment" ? 'e' : 'a';
            var suf = Path.GetFileNameWithoutExtension(p.Mdl).Split('_')[^1];
            var sk = $"chara/{p.Kind}/{letter}{p.Set:D4}/skeleton/{suf}/s0001/skl_{p.Code}{letter}{p.Set:D4}s0001.sklb";
            if (Maybe(sk, from)) h.Skeletons.Add(sk);
        }
        var eid = Sk($"base/b0001/eid_{C4(code)}b0001.eid");
        if (Maybe(eid, from)) h.Eid = eid;
        var facePap = $"chara/human/{C4(code)}/animation/f{face:D4}/resident/face.pap";
        if (Maybe(facePap, from)) h.FacePap.Add(facePap); else h.Open.Add($"no face pap {facePap}");
        foreach (var n in HumanPaps)
        {
            var own = $"chara/human/{C4(code)}/animation/a0001/bt_common/resident/{n}.pap";
            var fb = $"chara/human/c0101/animation/a0001/bt_common/resident/{n}.pap";
            if (Maybe(own, from)) h.Pap.Add(own);
            else if (data.FileExists(fb)) h.PapFallback.Add(fb);   // c0101 is the fallback of the player pipeline; its files are written by `collect players` into packs/common
            else h.Open.Add($"no resident pap {n} for {C4(code)} or c0101");
        }
        var ded = $"chara/human/{C4(code)}/animation/a0001/bt_common/pc_contentsaction/ded.pap";
        if (Maybe(ded, from)) h.Pap.Add(ded);
        else if (data.FileExists("chara/human/c0101/animation/a0001/bt_common/pc_contentsaction/ded.pap")) h.PapFallback.Add("chara/human/c0101/animation/a0001/bt_common/pc_contentsaction/ded.pap");

        // ---- tables the engine needs to colour and deform the parts (shared files, listed once)
        Need(HumanCmp, from);
        Need(HumanEqp, from);   // which body seams (atr_*) each worn set hides
        foreach (var s in StainTemplates) Maybe(s, from);
        // where each weapon type sits on the body (drawn / sheathed): the weapon type table and the race's own attach table
        if (h.Parts.Any(p => p.Kind == "weapon" && p.Mdl != ""))
        {
            if (Need(AttachTypes, from)) h.AttachTypes = AttachTypes; else h.Open.Add($"no weapon type table {AttachTypes}");
            var atch = $"chara/xls/attachoffset/{C4(code)}.atch";
            if (Maybe(atch, from)) h.Atch = atch; else h.Open.Add($"no attach table {atch}: the weapons keep the default hand bone");
        }

        foreach (var o in h.Open) problems.Add($"npc {string.Join("/", rec.Keys)} oid {rec.Oid}: {o}");
    }

    void WriteHuman(TomlWriter w, long oid, NpcRec n)
    {
        var h = n.Human!;
        w.Int("model_chara", n.ModelChara).Str("race", h.Race).Strs("race_lineage", h.Lineage).Flt("scale", n.Scale);
        w.Int("bnpc_customize", h.Customize).Int("npc_equip", h.Equip);
        w.Str("deformer", HumanPbd).Str("color_table", HumanCmp).Str("equipment_parameter", HumanEqp).Strs("dye_templates", StainTemplates.Where(files.ContainsKey));
        w.Strs("skeleton", h.Skeletons);
        if (h.Eid != "") w.Str("eid", h.Eid);
        if (h.Atch != "") w.Str("atch", h.Atch);
        if (h.AttachTypes != "") w.Str("attach_types", h.AttachTypes);
        w.Strs("pap_resident", h.Pap).Strs("pap_fallback", h.PapFallback);
        if (h.PapFallback.Count > 0) w.Str("pap_fallback_race", "c0101");
        w.Strs("face_pap", h.FacePap);
        w.Strs("open", h.Open);
        w.Blank();
        w.Comment("BNpcCustomize columns as read (name = source field of the sheet); colours are indices, not RGB.");
        w.Header($"npc.\"{oid}\".customize");
        foreach (var (f, v) in h.Raw) w.Int(f, v);
        w.Blank();
        foreach (var p in h.Parts)
        {
            w.ArrayHeader($"npc.\"{oid}\".part").Str("slot", p.Slot).Str("kind", p.Kind);
            if (p.Mdl != "") w.Str("mdl", p.Mdl).Str("race_code", p.Code);
            if (p.Set >= 0) w.Int("set", p.Set);
            if (p.Type >= 0) w.Int("type", p.Type);
            w.Int("variant", p.Variant).Str("source", p.Source);
            if (p.Imc != "") w.Str("imc", p.Imc).Int("imc_material_id", p.ImcMaterialId).Int("imc_attribute_mask", p.ImcAttributeMask).Int("imc_vfx_id", p.ImcVfxId);
            if (p.Mdl != "") w.Strs("materials", modelMaterials.GetValueOrDefault(p.Mdl) ?? new List<string>());
            if (p.Dye != 0 || p.Dye2 != 0)
            {
                w.Int("dye", p.Dye).Int("dye2", p.Dye2);
                if (p.DyeColor >= 0) w.Int("dye_color", p.DyeColor);
                if (p.Dye2Color >= 0) w.Int("dye2_color", p.Dye2Color);
            }
            if (p.Note != "") w.Str("note", p.Note);
            w.Blank();
        }
    }
}
