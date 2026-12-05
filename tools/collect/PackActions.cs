using Lumina.Excel;
using Sheets = Lumina.Excel.Sheets;

sealed partial class PackJob
{
    sealed class ActionRec
    {
        public long Id;
        public SortedSet<string> Keys = new(StringComparer.Ordinal);
        public long CasterOid = -1;           // from the caster hint table, -1 = unknown
        public string CasterModel = "";       // model id used for [SKL_ID] keys
        public bool CasterGuess;
        public long CastType, Range, Width;
        public bool HasOmenRow, OmenFlag0, OmenFlag1, TargetArea;
        public int OmenType, OmenK;
        public string Omen = "";
        public List<string> Cast = new(), Hit = new();
        public string KeyStart = "", KeyEnd = "", KeyHit = "";   // ActionTimeline.Key of each timeline ([SKL_ID] kept)
        public string TmbStart = "", TmbEnd = "", TmbHit = "";
        public string PapStart = "", PapEnd = "", PapHit = "";
        public List<string> AnimStart = new(), AnimEnd = new(), AnimHit = new();   // C009 names of each timeline
    }

    readonly SortedDictionary<long, ActionRec> actions = new();
    // model id -> paps of its actions (attached to the NPCs of that model in the index)
    readonly SortedDictionary<string, SortedSet<string>> modelActionPaps = new(StringComparer.Ordinal);
    int tmbWithAnim, tmbTotal, noTmbKey, sklGuess;

    static string KeyOf(RowRef<Sheets.ActionTimeline> r) => r.RowId == 0 || !r.IsValid ? "" : r.Value.Key.ToString();

    static void AddOnce(List<string> l, string v) { if (!l.Contains(v)) l.Add(v); }

    string ModelOfOid(long oid)
    {
        if (npcs.TryGetValue(oid, out var n)) return n.ModelId;
        if (oid >= 1_000_000) return "";
        var b = data.GetExcelSheet<Sheets.BNpcBase>()!.GetRowOrDefault((uint)oid);
        if (b is not { } bb || !bb.ModelChara.IsValid) return "";
        var m = bb.ModelChara.Value;
        return m.Type == 3 && m.Model != 0 ? $"m{m.Model:D4}" : m.Type == 2 && m.Model != 0 ? $"d{m.Model:D4}" : "";
    }

    /// <summary>action -> omen / cast / hit AVFX, TMB of the start / end / hit timelines, animation paps.
    /// Rules of XivExport Vfx/VfxExport.cs TeaVfxBatch: omen = Action.Omen path (vfx/omen/eff), cast = ActionCastVFX + the
    /// cast timeline's VFX + C012 of the start TMB, hit = C012 of the end and hit TMBs (chara/action/&lt;key&gt;.tmb, [SKL_ID] = the
    /// caster's model id). Animations: C009 of each TMB and the pap named by the timeline key in the caster's animation folder
    /// (XivExport Anim/ProgramAnim.cs ExportAnimated).</summary>
    void CollectActions()
    {
        var sheet = data.GetExcelSheet<Sheets.Action>()!;
        var hints = extra.Table("caster") ?? new TomlTable();
        var fallback = npcDefs.OrderBy(d => d.key, StringComparer.Ordinal).Select(d => ModelOfOid(d.oid)).Where(m => m != "").Distinct().ToList();

        foreach (var (id, names) in actionIds)
        {
            var rec = new ActionRec { Id = id };
            foreach (var n in names) rec.Keys.Add(n);
            actions[id] = rec;
            var from = $"action {id}";
            if (sheet.GetRowOrDefault((uint)id) is not { } row) { problems.Add($"action {id} ({string.Join("/", names)}): no Action row"); continue; }
            rec.CastType = row.CastType; rec.Range = row.EffectRange; rec.Width = row.XAxisModifier;
            rec.TargetArea = row.TargetArea;

            if (hints.Int(id.ToString()) is long oid) { rec.CasterOid = oid; rec.CasterModel = ModelOfOid(oid); }

            if (row.Omen.RowId != 0 && row.Omen.IsValid)
            {
                var o = row.Omen.Value;
                rec.HasOmenRow = true;
                rec.OmenType = (int)o.Type; rec.OmenFlag0 = o.RestrictYScale; rec.OmenFlag1 = o.LargeScale; rec.OmenK = (int)o.Unknown0;
                var p = o.Path.ToString();
                if (p != "")
                {
                    var path = $"vfx/omen/eff/{p}.avfx";
                    if (Avfx(path, "omen", from)) rec.Omen = path;
                }
            }
            void CastLoc(string loc)
            {
                if (loc == "") return;
                var path = $"vfx/common/eff/{loc}.avfx";
                if (Avfx(path, "cast", from)) AddOnce(rec.Cast, path);
            }
            if (row.VFX.RowId != 0 && row.VFX.IsValid && row.VFX.Value.VFX.IsValid) CastLoc(row.VFX.Value.VFX.Value.Location.ToString());
            string startKey = "";
            if (row.AnimationStart.RowId != 0 && row.AnimationStart.IsValid)
            {
                var cts = row.AnimationStart.Value;
                startKey = KeyOf(cts.Name);
                if (cts.VFX.RowId != 0 && cts.VFX.IsValid) CastLoc(cts.VFX.Value.Location.ToString());
            }

            foreach (var (which, key) in new[] { ("start", startKey), ("end", KeyOf(row.AnimationEnd)), ("hit", KeyOf(row.ActionTimelineHit)) })
            {
                if (key == "") { noTmbKey++; continue; }
                switch (which) { case "start": rec.KeyStart = key; break; case "end": rec.KeyEnd = key; break; default: rec.KeyHit = key; break; }
                var (tmbPath, model) = FindTmb(key, rec, fallback, from);
                if (tmbPath == "") continue;
                switch (which) { case "start": rec.TmbStart = tmbPath; break; case "end": rec.TmbEnd = tmbPath; break; default: rec.TmbHit = tmbPath; break; }
                var anims = which == "start" ? rec.AnimStart : which == "end" ? rec.AnimEnd : rec.AnimHit;
                TmbFile tmb;
                try { tmb = TmbFile.Parse(Bytes(tmbPath)); }
                catch (Exception e) { problems.Add($"{tmbPath}: cannot read ({e.Message})"); continue; }
                tmbTotal++;
                foreach (var e in tmb.Items)
                {
                    if (e.Magic == "C012" && e.Path.Length > 0)
                    {
                        var role = which == "start" ? "cast" : "hit";
                        if (Avfx(e.Path, role, tmbPath)) AddOnce(role == "cast" ? rec.Cast : rec.Hit, N(e.Path));
                    }
                    else if (e.Magic == "C009" && e.Path.Length > 0) AddOnce(anims, e.Path);
                }
                if (anims.Count > 0) tmbWithAnim++;
                // pap named by the timeline key, in the caster model's animation folder
                var papModel = key.Contains("[SKL_ID]") ? model : rec.CasterModel;
                if (papModel != "")
                {
                    var pap = $"chara/{KindDir(papModel)}/{papModel}/animation/a0001/bt_common/{key.Replace("[SKL_ID]", papModel)}.pap";
                    if (Maybe(pap, from))
                    {
                        switch (which) { case "start": rec.PapStart = pap; break; case "end": rec.PapEnd = pap; break; default: rec.PapHit = pap; break; }
                        if (!modelActionPaps.TryGetValue(papModel, out var set)) modelActionPaps[papModel] = set = new SortedSet<string>(StringComparer.Ordinal);
                        set.Add(pap);
                    }
                }
            }
        }
    }

    /// <summary>Animation paps of every model of the pack: the pap named by every action's start / end / hit timeline key, in each
    /// model's own animation folder, when the game has it. This is how the Waju-Sims exporter fills a boss's clips
    /// (XivExport Anim/ProgramAnim.cs monster-anim --aids: `{baseDir}/{key.Replace("[SKL_ID]", model)}.pap` for each action key).
    /// An action only plays its timeline on its caster, but the exporter keeps the clips of every action on every boss model.</summary>
    void CollectModelPaps()
    {
        var keys = actions.Values.SelectMany(a => new[] { a.KeyStart, a.KeyEnd, a.KeyHit }).Where(k => k != "").Distinct().OrderBy(k => k, StringComparer.Ordinal).ToList();
        var models = npcs.Values.Where(n => n.ModelId != "").Select(n => n.ModelId).Distinct().OrderBy(m => m, StringComparer.Ordinal).ToList();
        foreach (var m in models)
            foreach (var key in keys)
            {
                var pap = $"chara/{KindDir(m)}/{m}/animation/a0001/bt_common/{key.Replace("[SKL_ID]", m)}.pap";
                if (!Maybe(pap, $"model {m}")) continue;
                if (!modelActionPaps.TryGetValue(m, out var set)) modelActionPaps[m] = set = new SortedSet<string>(StringComparer.Ordinal);
                set.Add(pap);
            }
        // The timeline of a model-specific key (`mon_sp/[SKL_ID]/mon_sp012`) as each OTHER model of the pack plays it: the pap above
        // is collected for every model, so its timeline must be too (the game replaces [SKL_ID] by the id of whoever casts the
        // action; a script can have another model cast an action than the one the hint table names, e.g. Photon 18486 hinted on
        // m0361 and cast by Brute Justice m0300). Found by the previous animation agent: m0300/mon_sp012.tmb was missing.
        foreach (var m in models)
            foreach (var key in keys.Where(k => k.Contains("[SKL_ID]")))
            {
                var tmb = $"chara/action/{key.Replace("[SKL_ID]", m)}.tmb";
                if (!Maybe(tmb, $"model {m}")) continue;
                if (!modelActionTmbs.TryGetValue(m, out var set)) modelActionTmbs[m] = set = new SortedSet<string>(StringComparer.Ordinal);
                set.Add(tmb);
            }
    }

    // model id -> timelines (`[SKL_ID]` keys) of the actions as that model plays them
    readonly SortedDictionary<string, SortedSet<string>> modelActionTmbs = new(StringComparer.Ordinal);

    readonly SortedDictionary<long, (string avfx, string uiIcon, string mapIcon)> markers = new();

    /// <summary>Waymarks (A-D, 1-4): FieldMarker row -> VFX row -> vfx/common/eff/&lt;location&gt;.avfx, plus the UI and map icons
    /// (XivExport Vfx/BgVfxDump.cs field-markers lists the same columns). Generic: every pack with waymarks uses them.</summary>
    void CollectFieldMarkers()
    {
        var vfx = data.GetExcelSheet<Sheets.VFX>()!;
        foreach (var row in data.GetExcelSheet<Sheets.FieldMarker>()!)
        {
            var from = $"waymark {row.RowId}";
            var path = "";
            if (row.VFX.RowId != 0 && vfx.GetRowOrDefault(row.VFX.RowId) is { } v && v.Location.ToString() is { Length: > 0 } loc)
            {
                var p = $"vfx/common/eff/{loc}.avfx";
                if (Avfx(p, "marker", from)) path = p;
            }
            var ui = row.UiIcon != 0 ? PickIcon(row.UiIcon, from) ?? "" : "";
            var map = row.MapIcon != 0 ? PickIcon(row.MapIcon, from) ?? "" : "";
            if (path != "" || ui != "" || map != "") markers[row.RowId] = (path, ui, map);
        }
    }

    /// <summary>Extra effects named by path in tools/collect/extra/&lt;pack&gt;.toml ([extra.*] avfx = [...]).</summary>
    void CollectExtraAvfx()
    {
        foreach (var (src, t) in extra.Table("extra")?.Tables() ?? Enumerable.Empty<KeyValuePair<string, TomlTable>>())
            foreach (var p in t.Strs("avfx")) Avfx(p, "extra", "extra:" + src);
    }

    /// <summary>TMB of a timeline key. A key with [SKL_ID] is model specific: the caster's model when known, else the first model of the pack's
    /// NPCs whose file exists (flagged as a guess, listed in the report).</summary>
    (string path, string model) FindTmb(string key, ActionRec rec, List<string> fallback, string from)
    {
        if (!key.Contains("[SKL_ID]"))
        {
            var p = $"chara/action/{key}.tmb";
            return Need(p, from) ? (p, rec.CasterModel) : ("", "");
        }
        if (rec.CasterModel != "")
        {
            var p = $"chara/action/{key.Replace("[SKL_ID]", rec.CasterModel)}.tmb";
            if (Need(p, from)) return (p, rec.CasterModel);
            // the hinted caster has no such timeline: fall through to the guess, and say so
            problems.Add($"action {rec.Id}: timeline {key} not found for the hinted caster model {rec.CasterModel}");
        }
        foreach (var m in fallback)
        {
            var p = $"chara/action/{key.Replace("[SKL_ID]", m)}.tmb";
            if (Maybe(p, from))
            {
                rec.CasterGuess = true; rec.CasterModel = m; sklGuess++;
                return (p, m);
            }
        }
        problems.Add($"action {rec.Id}: timeline {key}: no model of the pack has it (caster {(rec.CasterOid >= 0 ? rec.CasterOid.ToString() : "unknown")})");
        return ("", "");
    }

    // ------------------------------------------------------------------ statuses, tethers, lock-ons

    sealed class StatusRec { public long Id; public SortedSet<string> Keys = new(StringComparer.Ordinal); public uint IconId; public string Icon = ""; public long Stacks; public List<string> StackIcons = new(); public string Hit = ""; public List<string> Loop = new();
        public int ParamEffect; public SortedDictionary<long, List<string>> LoopByParam = new(); public SortedDictionary<long, (NpcRec model, List<string> materials)> Transform = new(); }
    readonly SortedDictionary<long, StatusRec> statuses = new();

    static string IconPath(uint icon, bool hr) => $"ui/icon/{icon / 1000 * 1000:D6}/{icon:D6}{(hr ? "_hr1" : "")}.tex";   // XivExport Program.cs IconPath

    string? PickIcon(uint icon, string from) =>
        Maybe(IconPath(icon, true), from) ? IconPath(icon, true) : Maybe(IconPath(icon, false), from) ? IconPath(icon, false) : null;

    /// <summary>status -> icon (high-res when the game has it; one per stack), apply effect (Status.HitEffect -> StatusHitEffect.Location) and
    /// loop effects (Status.VFX -> StatusLoopVFX.VFX[]), as XivExport Program.cs ExportStatus and Vfx/VfxTethers.cs TeaStatus.</summary>
    void CollectStatuses()
    {
        var sheet = data.GetExcelSheet<Sheets.Status>()!;
        foreach (var (id, names) in statusIds)
        {
            var rec = new StatusRec { Id = id };
            foreach (var n in names) rec.Keys.Add(n);
            statuses[id] = rec;
            var from = $"status {id}";
            if (sheet.GetRowOrDefault((uint)id) is not { } s) { problems.Add($"status {id} ({string.Join("/", names)}): no Status row"); continue; }
            rec.IconId = s.Icon; rec.Stacks = s.MaxStacks;
            if (s.Icon != 0)
            {
                var ic = PickIcon(s.Icon, from);
                if (ic == null) problems.Add($"status {id}: icon {s.Icon} not in the game"); else rec.Icon = ic;
                for (var i = 1; i < s.MaxStacks; i++) { var sic = PickIcon(s.Icon + (uint)i, from); if (sic != null) rec.StackIcons.Add(sic); }
            }
            else notes.Add($"status {id} ({string.Join("/", names)}): Status row has no icon");
            if (s.HitEffect.RowId != 0 && s.HitEffect.IsValid && s.HitEffect.Value.Location.IsValid)
            {
                var loc = s.HitEffect.Value.Location.Value.Location.ToString();
                var path = $"vfx/common/eff/{loc}.avfx";
                if (loc != "" && Avfx(path, "status", from)) rec.Hit = path;
            }
            if (s.VFX.RowId != 0 && s.VFX.IsValid)
                foreach (var v in s.VFX.Value.VFX)
                    if (v.RowId != 0 && v.IsValid && v.Value.Location.ToString() is { Length: > 0 } loc)
                    {
                        var path = $"vfx/common/eff/{loc}.avfx";
                        if (Avfx(path, "status", from)) rec.Loop.Add(path);
                    }
            // The status' param (ids.toml `params`, the values the replay shows) names a row of another sheet, by the status'
            // ParamEffect column (docs/tech/p4-enrage-stasis-re.md A.5 and E; the client handler was not read: [inferred] rule,
            // the rows it reaches are proven).
            rec.ParamEffect = s.ParamEffect;
            foreach (var p in statusParams.GetValueOrDefault(id) ?? new SortedSet<long>())
            {
                if (s.ParamEffect == 28)        // param = StatusLoopVFX row: the loop effect of the status
                {
                    var list = new List<string>();
                    if (data.GetExcelSheet<Sheets.StatusLoopVFX>()!.GetRowOrDefault((uint)p) is { } lv)
                        foreach (var v in lv.VFX)
                            if (v.RowId != 0 && v.IsValid && v.Value.Location.ToString() is { Length: > 0 } loc)
                            {
                                var path = $"vfx/common/eff/{loc}.avfx";
                                if (Avfx(path, "status", $"{from} param {p}")) list.Add(path);
                            }
                    if (list.Count == 0) problems.Add($"status {id} param {p}: StatusLoopVFX row {p} gives no effect");
                    rec.LoopByParam[p] = list;
                }
                else if (s.ParamEffect == 2)    // param = Transformation row: the model the bearer turns into
                {
                    if (data.GetExcelSheet<Sheets.Transformation>()!.GetRowOrDefault((uint)p) is not { } tr || !tr.Model.IsValid)
                    { problems.Add($"status {id} param {p}: no Transformation / ModelChara row"); continue; }
                    var m = tr.Model.Value;
                    if (m.Type != 3 || m.Model == 0) { problems.Add($"status {id} param {p}: ModelChara {tr.Model.RowId} is not a monster"); continue; }
                    var t = new NpcRec { Kind = "monster", ModelId = $"m{m.Model:D4}", BaseId = $"b{m.Base:D4}", Variant = m.Variant == 0 ? 1 : m.Variant, ModelChara = tr.Model.RowId };
                    t.Keys.Add($"status {id} param {p}");
                    var dir = $"chara/monster/{t.ModelId}/obj/body/{t.BaseId}";
                    ReadImc(t, dir, t.BaseId);
                    var mdl = $"{dir}/model/{t.ModelId}{t.BaseId}.mdl";
                    if (!Need(mdl, from)) continue;
                    t.Mdl.Add(mdl);
                    var mats = new List<string>();
                    foreach (var name in MdlMaterialNames(Bytes(mdl)))
                    {
                        var mp = ResolveMaterial(mdl, name, t.Variant, t.ImcMaterialId, out _);
                        if (mp == null || !data.FileExists(mp)) { problems.Add($"status {id} param {p}: material {name} of {mdl} not found"); continue; }
                        AddMaterial(mp, $"{from} param {p}");
                        mats.Add(N(mp));
                    }
                    rec.Transform[p] = (t, mats);
                }
                else problems.Add($"status {id}: ids.toml gives params but ParamEffect {s.ParamEffect} is not a kind collect follows (28, 2)");
            }
        }
    }

    readonly SortedDictionary<long, (SortedSet<string> keys, string avfx)> tethers = new();

    /// <summary>tether id = Channeling row; its File column names vfx/channeling/eff/&lt;file&gt;.avfx (XivExport Program.cs ExportChanneling).</summary>
    void CollectTethers()
    {
        var sheet = data.GetExcelSheet<Sheets.Channeling>()!;
        foreach (var (id, names) in tetherIds)
        {
            var from = $"tether {id}";
            var name = sheet.GetRowOrDefault((uint)id)?.File.ToString() ?? "";
            var path = $"vfx/channeling/eff/{name}.avfx";
            if (name == "") { problems.Add($"tether {id} ({string.Join("/", names)}): Channeling row has no file"); tethers[id] = (names, ""); continue; }
            tethers[id] = (names, Avfx(path, "tether", from) ? path : "");
        }
    }

    readonly SortedDictionary<long, (SortedSet<string> keys, string avfx)> lockons = new();

    /// <summary>head marker (ICON_*) = Lockon row; its IconName names vfx/lockon/eff/&lt;name&gt;.avfx (XivExport Program.cs ExportLockon).</summary>
    void CollectLockons()
    {
        var sheet = data.GetExcelSheet<Sheets.Lockon>()!;
        foreach (var (id, names) in iconIds)
        {
            var from = $"lockon {id}";
            var name = sheet.GetRowOrDefault((uint)id)?.IconName.ToString() ?? "";
            var path = $"vfx/lockon/eff/{name}.avfx";
            if (name == "") { problems.Add($"lock-on {id} ({string.Join("/", names)}): Lockon row has no icon name"); lockons[id] = (names, ""); continue; }
            lockons[id] = (names, Avfx(path, "lockon", from) ? path : "");
        }
    }
}
