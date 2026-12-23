# TEA パックのテキスト、日本語（06-i18n.md）。en.ftl から翻訳。ゲーム内名称（アクション、ステータス、NPC）は game.ja.toml から。
# 語彙: 頭割り（Stack）、散開（Spread）、タンク強攻撃（Tankbuster）、テザー、ワイプ。

tea-pack-name = The Epic of Alexander (Ultimate)
tea-strat-lpdu = LPDU
tea-strat-naur = NAUR
tea-strat-jp = JP

## P1 リビングリキッド
# P1:6
tea-p1-name = [P1] リビングリキッド

## 開始地点 (P1:152-153)
tea-p1-start-pull = プル
tea-p1-start-tornadoes-1 = 竜巻 1
tea-p1-start-dolls = ドール
tea-p1-start-protean-1 = プロティアン 1
tea-p1-start-tank-tethers = タンクのテザー
tea-p1-start-throttle = 窒息
tea-p1-start-protean-2 = プロティアン 2

## メニューの機構 (P1:142-147)
tea-p1-mech-opening-tornadoes-1 = 開幕 + 竜巻 1
tea-p1-mech-dolls-exhaust = ドール / 汚染蒸気
tea-p1-mech-protean-1 = プロティアン 1
tea-p1-mech-tank-tethers-drainage = タンクのテザー / ドレナージ
tea-p1-mech-throttle = 窒息
tea-p1-mech-protean-2 = プロティアン 2

## 選択肢 (P1:131-136)
tea-choice-p1-tornado1 = 竜巻 1：相対的な北
tea-choice-p1-hand1 = 1番目のハンド
tea-choice-p1-embolus1 = エンボラスなしの竜巻（相対）
tea-choice-p1-hand2 = 2番目のハンド
tea-choice-p1-embolus2 = エンボラスなしの竜巻 2（相対）
tea-choice-p1-tornado2 = 竜巻 2：相対的な北
tea-choice-p1-throttle-a = 窒息：対象外のプレイヤー 1
tea-choice-p1-throttle-b = 窒息：対象外のプレイヤー 2
# P1:132
tea-opt-p1-hand-parting = パーティング（一緒に）
tea-opt-p1-hand-prayer = プレイヤー（離れて）
# P1:133
tea-opt-west = 西
tea-opt-south = 南
tea-opt-east = 東
# P1:129 役割キー（大文字）
tea-opt-role-t1 = MT
tea-opt-role-t2 = ST
tea-opt-role-h1 = H1
tea-opt-role-h2 = H2
tea-opt-role-m1 = D1
tea-opt-role-m2 = D2
tea-opt-role-r1 = D3
tea-opt-role-r2 = D4

## NPC 名（表示名。ソースに BNpcName の ID はない）
# P1:166
tea-npc-living-liquid = リビングリキッド
# P1:278
tea-npc-liquid-hand = リキッドハンド
# P1:289
tea-npc-liquid-rage = リキッドレイジ
# P1:391
tea-npc-jagd-doll = ヤークトドール
# P1:486
tea-npc-embolus = エンボラス

## NPC の上のラベル
# P1:186, P1:359
tea-p1-hand-label-parting = リキッドハンド - パーティング
tea-p1-hand-label-prayer = リキッドハンド - プレイヤー
# P1:374
tea-p1-hand-label = リキッドハンド
# P1:711
tea-p1-liquid-label-defeated = リビングリキッド（撃破）

## 失敗行で使う術名 (hit / check_overlaps, SEQ:867, SEQ:893)
# P1:321
tea-p1-fluid-swing = フルイドスイング
# P1:336
tea-p1-fluid-strike = フルイドストライク
# P1:441, P1:551
tea-p1-protean-wave-cones = プロティアンウェイブ（扇形）
# P1:458, P1:573
tea-p1-invisible-protean-wave-cones = 不可視のプロティアンウェイブ（扇形）
# P1:470
tea-p1-exhausts = 汚染蒸気
# P1:557
tea-p1-protean-wave = プロティアンウェイブ
# P1:583
tea-p1-invisible-protean-wave = 不可視のプロティアンウェイブ
# P1:611
tea-p1-2nd-invisible-protean-wave = 2回目の不可視のプロティアンウェイブ
tea-p1-2nd-invisible-protean-wave-cones = 2回目の不可視のプロティアンウェイブ（扇形）
# P1:606
tea-p1-sluice-puddles = スルースの水たまり

## 失敗とデス（kill() の理由。「死亡: 」の後に表示）
# P1:320
tea-p1-fail-fluid-swing = { $who } はフルイドスイングを受けた。
# P1:335
tea-p1-fail-fluid-strike = { $who } はフルイドストライクを受けた。
# P1:371
tea-p1-fail-hand-parting = ハンド・オブ・パーティング：ボス間距離 { $dist } y（一緒にいる必要あり）。
# P1:373
tea-p1-fail-hand-prayer = ハンド・オブ・プレイヤー：ボス間距離 { $dist } y（離す必要あり）。
# P1:437
tea-p1-death-tornado-wave = { $who } は { $target } を狙ったプロティアンウェイブを受けた。
# P1:456
tea-p1-death-invisible-tornado-wave = { $who } は { $target } を狙った不可視のプロティアンウェイブを受けた。
# P1:653
tea-p1-death-drainage = { $who } はドレナージを受けた（{ $target } へのタンク強攻撃）。
# P1:695
tea-p1-death-throttle = { $who }：窒息の時間切れ（解除されず）。
# P1:729
tea-p1-fail-embolus = { $who } がエンボラス（爆発）に触れた。
# P1:751
tea-p1-fail-void-zone = { $who } がリキッドレイジの無効地帯に入った。
# P1:768
tea-p1-fail-doll-fed-early = { $who } のドールを HP 25% 超で餌やりした（複雑性還元）。
# hp.toml [[gap]]（ユーザー判断 2026-12-02）
tea-p1-wipe-hand-of-pain-gap = ワイプ: ハンド・オブ・ペイン時、リビングリキッド（{ $a }%）とリキッドハンド（{ $b }%）の HP 差が { $gap }%（上限 { $max }%）を超えた。

## P2 ブルートジャスティス + クルーズチェイサー (P2 = scenes/tea/p2/tea_p2_seq.gd)
# P2:6
tea-p2-name = [P2] ブルートジャスティス + クルーズチェイサー

## 開始地点 (P2:208-210)
tea-p2-start-limit-cut = 幕間（リミッターカット）
tea-p2-start-bosses = ボス（Nisi）
tea-p2-start-chakrams = チャクラム
tea-p2-start-wl-1 = 1回目の水/雷
tea-p2-start-missiles = ミサイル / カウント
tea-p2-start-verdict = 最後の審判：開廷
tea-p2-start-wl-3 = 3回目の水/雷
tea-p2-start-gavel = 最後の審判：結審
tea-p2-start-after-gavel = 結審後
tea-p2-start-before-pass-3 = 3回目の通過前

## メニューの機構 (P2:197-203)
tea-p2-mech-limit-cut = 幕間（リミッターカット）
tea-p2-mech-nisi-chakrams-wl-1 = Nisi + チャクラム + 水/雷 1
tea-p2-mech-missiles-enumeration = ミサイル / カウント
tea-p2-mech-verdict-wl-2 = 開廷 + 水/雷 2
tea-p2-mech-pass-3-wl-3-gavel = 3回目の通過 + 水/雷 3 + 結審
tea-p2-mech-after-gavel = 結審後（BPOG）

## 選択肢 (P2:177-191)
tea-choice-p2-lc-low = リミッターカット：1～4番の4つの役割
tea-choice-p2-lc-low-order = リミッターカット：その4つの役割の1～4番の割り当て（役割順）
tea-choice-p2-lc-high-order = リミッターカット：残り4つの役割の5～8番の割り当て（役割順）
tea-choice-p2-lc-numbers = リミッターカット：各役割の番号
tea-choice-p2-blaster-axis = ホークブラスター：1本目の軸
tea-choice-p2-nisi-initial = 初期の Nisi 付与
tea-choice-p2-lightning-dps = 1回目の雷（DPS）
tea-choice-p2-water-healer = 1回目の水（ヒーラー）
tea-choice-p2-chakram-axis = チャクラムの軸
tea-choice-p2-chakram-t1 = チャクラム1の狙い
tea-choice-p2-chakram-t2 = チャクラム2の狙い（他のプレイヤー）
tea-choice-p2-ot-cleave = ST対スピンクラッシャー（範囲攻撃）
tea-choice-p2-ot-shield = ST のプラズマシールドの向き
tea-choice-p2-ice-tank = Ice Missile（タンク）
tea-choice-p2-enum = カウント（2 DPS）
tea-choice-p2-water2 = 2回目の水（タンク以外）
tea-choice-p2-water3 = 3回目の水（タンク以外）
tea-choice-p2-water4 = 4回目の水（タンク以外）
# 軸 P2:93
tea-opt-axis-nw-se = 北西-南東
tea-opt-axis-n-s = 北-南
tea-opt-axis-ne-sw = 北東-南西
tea-opt-axis-e-w = 東-西
# P2:179
tea-opt-p2-nisi-dps = 4 DPS
tea-opt-p2-nisi-supports = 4 サポーター
# P2:185
tea-opt-p2-ot-cleave-dodge = 回避
tea-opt-p2-ot-cleave-fail = 失敗（前に留まる）
# P2:186
tea-opt-p2-ot-shield-middle = 中央
tea-opt-p2-ot-shield-10 = 10°ずれ（OK）
tea-opt-p2-ot-shield-35 = 50°ずれ（失敗）
# P2:187
tea-opt-p2-ice-mt = MT（BJ）
tea-opt-p2-ice-ot = ST（CC）
# P2:188
tea-opt-p2-enum-m1-m2 = D1+D2
tea-opt-p2-enum-m1-r1 = D1+D3
tea-opt-p2-enum-m1-r2 = D1+D4
tea-opt-p2-enum-m2-r1 = D2+D3
tea-opt-p2-enum-m2-r2 = D2+D4
tea-opt-p2-enum-r1-r2 = D3+D4

## NPC 名（表示名。ソースに BNpcName の ID はない）
# P2:358
tea-npc-brute-justice = ブルートジャスティス
# P2:359
tea-npc-cruise-chaser = クルーズチェイサー
# P2:1019
tea-npc-steam-chakram = スチームチャクラム
# P2:1006
tea-npc-gelid-gaol = アイスジェイル
# P2:1415
tea-npc-plasma-shield = プラズマシールド

## ボスのセリフ (yell, ソースの text_en)
# P2:1336
tea-p2-yell-final-judgment = コンバットシステム……「最後ノ審判モード」ニ移行！

## Nisi の文字 (LETTERS P2:61)
tea-p2-letter-0 = α
tea-p2-letter-1 = β
tea-p2-letter-2 = γ
tea-p2-letter-3 = δ
# P2:1610
tea-p2-no-nisi = Nisi なし
# P2:980
tea-p2-kind-water = 水
tea-p2-kind-lightning = 雷

## 失敗行で使う術名 (hit / check_overlaps, SEQ:867, SEQ:893)
# P2:663
tea-p2-alpha-sword = アルファソード
# P2:676
tea-p2-super-blassty-charge = スーパーブラスティ・チャージ
# P2:1090
tea-p2-hawk-blasters = ホークブラスター
# P2:969
tea-p2-crashing-wave = クラッシュウェーブ
tea-p2-crashing-thunder = クラッシュサンダー

## 失敗とデス
# P2:569
tea-p2-death-hawk-blaster = { $who } はホークブラスターを受けた。
# P2:701
tea-p2-death-lc-aimed = { $who } は { $target } を狙った { $spell } を受けた。
# P2:759-760
tea-p2-wipe-2nd-nisi = ワイプ: { $who } が2回目の最後の判決 Nisi を受けた（既に { $held }、さらに { $given }）。
# P2:827-828
tea-p2-death-nisi-touch = { $a }（{ $la }）と { $b }（{ $lb }）が異なる Nisi で接触した。
# P2:975
tea-p2-fail-water-count = { $spell }：頭割りが { $count } 人（3〜6人必要）。
# P2:977
tea-p2-fail-lightning-count = { $spell }：頭割りが { $count } 人（ちょうど2人必要）。
# P2:980
tea-p2-death-stack-vuln = { $who } は { $kind } の弱点状態で { $spell } を受けた。
# P2:1063
tea-p2-death-chakram = { $who } はビームチャクラムを受けた。
# P2:1147
tea-p2-death-spin-crusher = { $who } はスピンクラッシャーを受けた。
# P2:1248
tea-p2-death-earth-missile = { $who } はアースミサイルを受けた。
# P2:1294
tea-p2-death-enumeration = { $holder } のカウントが { $count } 人（ちょうど3人必要）。
# P2:1303
tea-p2-death-ice-missile = { $who } は Ice Missile を受けた。
# P2:1307
tea-p2-fail-tornado-not-frozen = 1つ目の竜巻が Ice Missile で凍結されなかった（プロペラウィンドのためのアイスジェイルがない）。
# P2:1324
tea-p2-fail-mine-not-soaked = 地雷 { $n } を受け止められなかった（地雷大爆発）。
# P2:1394
tea-p2-death-flarethrower = { $who } は大火炎放射を受けた。
# P2:1400
tea-p2-fail-flare-missed = 大火炎放射が2つ目の竜巻を外した（残り、後でワイプにつながる）。
# P2:1414
tea-p2-fail-plasma-shield = プラズマシールドが闘技場の中央を向いていない（{ $off }° ずれ、最大 { $max }°）：パーティは正面からしか攻撃できない。
# ユーザー判断 2026-12-02
tea-p2-wipe-plasma-shield = ワイプ: プラズマシールドがパーティ側を向いていない（{ $off }° ずれ、最大 { $max }°）：ダメージを与えられず、クルーズチェイサーの狂乱でワイプする。
# P2:1599
tea-p2-death-propeller = { $who } はプロペラウィンドを受けた（アイスジェイルの後ろにいなかった）。
# P2:1609-1610
tea-p2-fail-gavel = 結審：{ $who } は { $holds } を保持、判決 { $judgment }。
# P2:1671
tea-p2-death-drp = { $who } はダブルロケットパンチを受けた。
# P2:1673
tea-p2-fail-drp-not-shared = ダブルロケットパンチが両タンクで頭割りされていない。
# P2:1700
tea-p2-death-super-jump = { $who } は { $target } へのスーパージャンプを受けた。
# P2:1724
tea-p2-fail-apoc-ray = { $who } はアポカリプティクレイを受けた。
# P2:1763
tea-p2-fail-rage-touch = ワイプ: { $who } がリキッドレイジの竜巻に接触した。

## P3 アレキサンダー・プライム (P3 = scenes/tea/p3/tea_p3_seq.gd, SZ = scenes/tea/p3/tea_p3_slow_zones.gd)
# P3:6
tea-p3-name = [P3] アレキサンダー・プライム

## 開始地点 (P3:331-333)
tea-p3-start-temporal-stasis = 時間停止
tea-p3-start-chastening-heat-1 = 神罰の熱線 1
tea-p3-start-inception = 時空潜行
tea-p3-start-inception-flarethrowers = 時空潜行：大火炎放射
tea-p3-start-inception-debuffs = 時空潜行：デバフ
tea-p3-start-chastening-heat-2 = 神罰の熱線 2
tea-p3-start-wormhole = 次元断絶
tea-p3-start-ih-enumeration = 浄化の熱線 / カウント
tea-p3-start-mega-holy-j-storm = メガホーリー / ジャスティスストーム

## メニューの機構 (P3:319-326)
tea-p3-mech-temporal-stasis = 時間停止
tea-p3-mech-chastening-heat-divine-spear = 神罰の熱線 / 聖なる炎
tea-p3-mech-inception = 時空潜行
tea-p3-mech-chastening-heat-2 = 神罰の熱線 2
tea-p3-mech-wormhole = 次元断絶のマーチ
tea-p3-mech-ih-enumeration = 浄化の熱線 / カウント
tea-p3-mech-mega-holy-j-storm = メガホーリー / ジャスティスストーム

## 選択肢 (P3:296-313)
tea-choice-p3-stasis-cc = 時間停止：クルーズチェイサー
tea-choice-p3-stasis-sup = 時間停止：サポーター
tea-choice-p3-stasis-dps = 時間停止：DPS
tea-choice-p3-inc-alex = 時空潜行：アレキサンダー
tea-choice-p3-inc-bj = 時空潜行：ブルートジャスティス
tea-choice-p3-inc-tethers = 時空潜行：スフィアのテザー
tea-choice-p3-inc-spheres = 時空潜行：テザーされた者のスフィア（役割順；N = アレキサンダー側）
tea-choice-p3-inc-descend = 時空潜行：スフィアのおとりが下降（各側）
tea-choice-p3-heart-dir = 時空潜行：ハートの出口
tea-choice-p3-inc-tank = 時空潜行：接近禁止命令のタンク
tea-choice-p3-inc-dps = 時空潜行：DPS のデバフ（他: 加重罰）
tea-choice-p3-wh-bj = 次元断絶：ブルートジャスティス
tea-choice-p3-chakram-t1 = 次元断絶：チャクラム1の狙い
tea-choice-p3-chakram-t2 = 次元断絶：チャクラム2の狙い（他のプレイヤー）
tea-choice-p3-wh-layout = 次元断絶：穴の配置
tea-choice-p3-wh-low = 次元断絶：1～4番の4つの役割
tea-choice-p3-wh-low-order = 次元断絶：その4つの役割の1～4番の割り当て（役割順）
tea-choice-p3-wh-high-order = 次元断絶：残り4つの役割の5～8番の割り当て（役割順）
tea-choice-p3-wh-numbers = 次元断絶：各役割の番号
tea-choice-p3-ih-target = 浄化の熱線：対象
tea-choice-p3-enum = カウント（2 DPS）
# P3:299
tea-opt-north = 北
# P3:307
tea-opt-north-west = 北西
tea-opt-north-east = 北東
# P3:271 $a .. $d = 順列の短い役割表記（STASIS_KINDS の順）
tea-opt-p3-stasis = 青（離れる）{ $a } ・ 緑（近づく）{ $b } ・ AA { $c } ・ なし { $d }
# P3:293 $a = テザーの DPS, $b = 集団罰の DPS（短い役割表記）
tea-opt-p3-inc-dps = テザー { $a } ・ 集団罰 { $b }
# P3:303
tea-opt-p3-descend-1st = 役割順で1番目
tea-opt-p3-descend-2nd = 役割順で2番目
# HEART_DIRS P3:132
tea-opt-nne = 北北東
tea-opt-ene = 東北東
tea-opt-ese = 東南東
tea-opt-sse = 南南東
tea-opt-ssw = 南南西
tea-opt-wsw = 西南西
tea-opt-wnw = 西北西
tea-opt-nnw = 北北西
# P3:310
tea-opt-p3-wh-layout-0 = 西北西 + 東南東（9:45 / 3:45）
tea-opt-p3-wh-layout-1 = 西南西 + 東北東（8:15 / 2:15）

## NPC 名（表示名。ソースに BNpcName の ID はない）
# P3:536
tea-npc-alexander-prime = アレキサンダー・プライム
# P3:966
tea-npc-plasmasphere = プラズマスフィア
# P3:1065
tea-npc-shanoa = シャノア
# P3:1114
tea-npc-true-heart = 真心
# P3:1100
tea-npc-judgment-crystal = 審判の結晶
# P3:1522
tea-npc-wormhole = 次元断絶
# SZ:36
tea-npc-plasmasphere-zone = プラズマスフィアの範囲

## ボスのセリフ (yell, ソースの text_en)
# P3:700
tea-p3-yell-creator = 我はアレキサンダー……機械仕掛けの神なり……。 理想郷に到る道を導くため……我が審判を受けよ……。

## 失敗行で使う術名 (hit, SEQ:867)
# P3:835, P3:1378, P3:1635
tea-p3-alpha-sword = アルファソード
# P3:841, P3:1189
tea-p3-flarethrower = 大火炎放射
# P3:825, P3:1309
tea-p3-plaint-of-severity = 重罰の神判
# P3:1306
tea-p3-plaint-of-solidarity = 連帯の神判
# P3:1648
tea-p3-super-blassty-charge = スーパーブラスティ・チャージ

## 失敗とデス
# P3:813
tea-p3-death-house-arrest = { $who }：接近強制命令のテザーが長すぎる（{ $dist } y > 5）。
# P3:820, P3:1291
tea-p3-death-restraining-order = { $who }：接近禁止命令のテザーが短すぎる（{ $dist } y < 30）。
# P3:854, P3:1377, P3:1660
tea-p3-death-aimed = { $who } は { $target } を狙った { $spell } を受けた。
# P3:856
tea-p3-death-aa-baited = { $who }（加重罰）が { $spell } を誘導した。
# P3:902
tea-p3-death-chastening = { $who } は { $target } への神罰の熱線を受けた。
# P3:918
tea-p3-death-divine-spear = { $who } は聖なる炎を受けた。
# P3:1023
tea-p3-death-aetheroplasm = { $who } は { $bait } の爆雷起爆を受けた。
# P3:1031
tea-p3-fail-em-burst = ワイプ: 超電磁爆発（{ $who } の爆雷起爆が別のものと重なった、{ $dist } y）。
# P3:1076
tea-p3-fail-crystals-touch = ワイプ: 審判の結晶の範囲が接触（{ $a } / { $b }：{ $dist } y < { $min }）。
# P3:1083
tea-p3-fail-crystal-off-path = ワイプ: { $who } の審判の結晶が心臓の経路から外れている（線から { $dist } y > { $max }）。
# P3:1098
tea-p3-death-judgment-crystal = { $who } は { $bearer } の審判の結晶を受けた。
# P3:1302
tea-p3-death-shared-sentence = 集団罰が { $holder } に { $count } 人（3人必要）。
# P3:1305
tea-p3-death-aa-in-shared = { $who }（加重罰）が集団罰の範囲に入った。
# P3:1322, P3:1706
tea-p3-death-sacrament = { $who } は十字の秘蹟を受けた。
# P3:1405
tea-p3-death-super-jump = { $who } は { $target } へのスーパージャンプを受けた。
# P3:1558
tea-p3-death-chakram = { $who } はビームチャクラムを受けた。
# P3:1662
tea-p3-fail-lc-missed = { $spell } は { $target } を外した（位置が違う）。
# P3:1764
tea-p3-death-apocalyptic-ray = { $who } はアポカリプティクレイを受けた。
# P3:1777
tea-p3-fail-confession-west = ワイプ: 強制告解（罪の意識 { $n } で西側の次元断絶を受け止めなかった）。
tea-p3-fail-confession-east = ワイプ: 強制告解（罪の意識 { $n } で東側の次元断絶を受け止めなかった）。
# P3:1781
tea-p3-death-wormhole-soak = { $who }（#{ $number }）が罪の意識 { $n } で次元断絶の中に入った。
# P3:1921
tea-p3-fail-incinerating-heat = 浄化の熱線（{ $who }）：頭割りが { $count }/8 人。
# P3:1923
tea-p3-death-incinerating-heat = { $who }：浄化の熱線が { $count } 人でしか頭割りされていない。
# P3:1953
tea-p3-death-enumeration = { $holder } のカウントが { $count } 人（ちょうど3人必要）。
# P3:688 コンソールの行のみ
tea-p3-console-left-arena = { $who } が闘技場を離れた。

## P4 パーフェクト・アレキサンダー (P4 = scenes/tea/p4/tea_p4_seq.gd)
# P4:6
tea-p4-name = [P4] パーフェクト・アレキサンダー

## 開始地点 (P4:347-350)
tea-p4-start-final-word = 確定判決
tea-p4-start-optical-sight = 照準
tea-p4-start-fate-alpha = 未来確定α
tea-p4-start-ocp-1 = 加重誅罰 1
tea-p4-start-fate-beta = 未来確定β
tea-p4-start-ocp-2 = 加重誅罰 2
tea-p4-start-aj-1 = 聖なる大審判 1
tea-p4-start-aj-2 = 聖なる大審判 2
tea-p4-start-temporal-interference = 時空干渉

## メニューの機構 (P4:332-342)
tea-p4-mech-final-word = 確定判決
tea-p4-mech-optical-sight = 照準
tea-p4-mech-fate-alpha = 未来確定α
tea-p4-mech-ocp-1 = 加重誅罰 1
tea-p4-mech-fate-beta = 未来確定β
tea-p4-mech-ocp-2 = 加重誅罰 2
tea-p4-mech-aj-1 = 聖なる大審判 1
tea-p4-mech-aj-2 = 聖なる大審判 2
tea-p4-mech-temporal-interference-prison = 時空干渉 / 時の牢獄

## 選択肢 (P4:298-326)
tea-choice-p4-fw-light = 確定判決：光の信標
tea-choice-p4-fw-dark = 確定判決：闇の信標
tea-choice-p4-fw-light-followers = 確定判決：光の追従者3人（信標でない6人の中の順位、役割順）
tea-choice-p4-fw-ordained = 確定判決：命令の順番
tea-choice-p4-opt-order = 照準の順番
tea-choice-p4-opt-t1 = 照準：頭割り対象 1
tea-choice-p4-opt-t2 = 照準：頭割り対象 2（別の色）
tea-choice-p4-alpha-ss = 未来確定α：集団罰
tea-choice-p4-alpha-def = 未来確定α：誹謗
tea-choice-p4-alpha-assault = 未来確定α：加重罰の3人（他の6人の中の順位、役割順）
tea-choice-p4-alpha-soak = 未来確定α：分身が集団罰を受け止める（フィルム）
tea-choice-p4-alpha-safe = 未来確定α：安全な分身
tea-choice-p4-alpha-ord1 = 未来確定α：1番目の命令
tea-choice-p4-alpha-ord2 = 未来確定α：2番目の命令
tea-choice-p4-beta-lb = 未来確定β：光の信標
tea-choice-p4-beta-db = 未来確定β：闇の信標
tea-choice-p4-beta-light-ranks = 未来確定β：光の追従者3人（信標でない6人の中の順位、役割順）
tea-choice-p4-beta-light-kinds = 未来確定β：光の追従者のテザー（光3人の中の順位）
tea-choice-p4-beta-dark-kinds = 未来確定β：闇の追従者のテザー（闇3人の中の順位）
tea-choice-p4-beta-mech = 未来確定β：ジャンプの後
tea-choice-p4-beta-jumper = 未来確定β：ジャンプする北側の分身
tea-choice-p4-beta-donut = 未来確定β：ドーナツの分身
tea-choice-p4-beta-light-arrow = 未来確定β：分身の矢印（光の信標 / 闇のペア / 闇なし）
tea-choice-p4-beta-short = 未来確定β：マーチ後の分身の短いテザーのペア
tea-choice-p4-beta-long = 未来確定β：マーチ後の分身の長いテザーのペア
tea-choice-p4-beta-tap = 未来確定β：光の信標が最後に引き寄せた光を叩く
tea-choice-p4-aj1-order = 聖なる大審判 1：トリネの順番
tea-choice-p4-aj2-order = 聖なる大審判 2：トリネの順番
# P4:301
tea-opt-p4-still-motion = 静止 > 移動
tea-opt-p4-motion-still = 移動 > 静止
# P4:302
tea-opt-p4-stack-spread = 頭割り > 散開
tea-opt-p4-spread-stack = 散開 > 頭割り
# P4:308-309
tea-opt-p4-soak-0 = 誰もなし（共有の分身のみ）
tea-opt-p4-soak-1 = 分身 1
tea-opt-p4-soak-2 = 分身 2
tea-opt-p4-soak-3 = 分身 3
# P4:311-312
tea-opt-p4-motion = 移動
tea-opt-p4-stillness = 静止
# P4:538-539: $a, $b, $c = 光 / 闇の中の順位（役割順）：投影 3, 5, 7 / 2, 4, 6 を持つ役割
tea-opt-p4-beta-light-kinds = 光、テザーなし（集団罰）{ $a } ・ 光、短いテザー { $b } ・ 光、長いテザー { $c }
tea-opt-p4-beta-dark-kinds = 闇、テザーなし { $a } ・ 闇、短いテザー { $b } ・ 闇、長いテザー { $c }
# P4:317
tea-opt-p4-spread = 散開
tea-opt-p4-stack = 頭割り
# P4:318
tea-opt-p4-jumper-nne = 北北東（北北西：照準）
tea-opt-p4-jumper-nnw = 北北西（北北東：照準）
# P4:320-321
tea-opt-p4-arrow-west = 光は1（西壁）、闇は3、闇なしは2で終わる
tea-opt-p4-arrow-east = 光は2（東壁）、闇は4、闇なしは1で終わる
# P4:322-323
tea-opt-p4-tether-breaks = 切れる（両方の分身が死亡）
tea-opt-p4-tether-holds = 持続（両方生存）
# P4:324
tea-opt-p4-tap-kills = 倒す
tea-opt-p4-tap-misses = 外す（届かない）
# P4:296 AJ_ORDERS
tea-opt-p4-aj-0 = 1 > 4 > S
tea-opt-p4-aj-1 = 1 > S > 4
tea-opt-p4-aj-2 = 4 > 1 > S
tea-opt-p4-aj-3 = 4 > S > 1
tea-opt-p4-aj-4 = S > 1 > 4
tea-opt-p4-aj-5 = S > 4 > 1

## NPC 名（表示名。ソースに BNpcName の ID はない）
# P4:502, P4:1053
tea-npc-perfect-alexander = パーフェクト・アレキサンダー
# P4:1040
tea-npc-fate-projection = Fate Projection

## NPC の上のラベル
# P4:1346 "%s: %s"（役割名、明かされた言葉を " > " で連結）。観戦者設定 show_clone_text のときのみ表示
tea-p4-clone-label-0 = { $who }
tea-p4-clone-label-1 = { $who }: { $w1 }
tea-p4-clone-label-2 = { $who }: { $w1 } > { $w2 }
tea-p4-clone-label-3 = { $who }: { $w1 } > { $w2 } > { $w3 }
# P4:1372 ほか
tea-p4-word-move = 移動
tea-p4-word-stop = 停止
tea-p4-word-defamation = 誹謗
tea-p4-word-nothing = なし
tea-p4-word-shared = 共有
tea-p4-word-aggravated = 加重
tea-p4-word-light = 光
tea-p4-word-dark = 闇
tea-p4-word-short-tether = 短いテザー
tea-p4-word-long-tether = 長いテザー
tea-p4-word-beacon = 信標
tea-p4-word-no-tether = テザーなし
# P4:1930
tea-p4-label-pa-stack = パーフェクト・アレキサンダー：頭割り
tea-p4-label-pa-spread = パーフェクト・アレキサンダー：散開
# P4:1974 ($dir = 東 / 西 / 南, コードから渡される)
tea-p4-label-pa-donut = パーフェクト・アレキサンダー：ドーナツ（{ $dir }）

## 失敗行で使う術名
# P4:954, P4:2122
tea-p4-collective-reprobation = 群の断罪
# P4:956, P4:2124
tea-p4-individual-reprobation = 個の断罪

## 失敗とデス
# P4:755
tea-p4-death-ordained = { $who } は { $what } の間に{ $verb }（{ $order }）。
tea-p4-word-stood-still = 静止していた
tea-p4-word-moved = 動いていた
tea-p4-what-final-word = 確定判決
tea-p4-what-fate-alpha = 未来確定α
tea-p4-ordained-motion = 行動命令
tea-p4-ordained-stillness = 静止命令
# P4:793
tea-p4-death-marched-out = { $who } は闘技場から連れ出された。
# P4:813
tea-p4-death-march-light = { $who } は光の信標から { $dist } y の位置で強制マーチを開始（{ $min } 以上必要）。
# P4:819
tea-p4-death-march-dark = { $who } は闇の信標から { $dist } y の位置で強制マーチを開始（{ $max } 以下必要）。
# P4:967
tea-p4-death-spread = { $who } は { $src } の { $spell } を受けた。
# P4:980
tea-p4-death-stack = { $src } の { $spell } が { $count } 人（{ $needed } 人必要）。
# P4:1618
tea-p4-death-obloquy = { $who } は { $holder } の誹謗（汚名の神判）を受けた。
# P4:1633
tea-p4-death-shared = { $holder } の集団罰が { $count } 人（{ $needed } 人必要）。
# P4:1636
tea-p4-death-aa-shared = { $who }（加重罰）が集団罰を受けてしまった。
# P4:1649
tea-p4-death-sacrament = { $who } は十字の秘蹟を受けた（分身 { $clone }）。
# P4:1692
tea-p4-death-ocp = { $who } は { $target } への加重誅罰を受けた。
# P4:1694
tea-p4-fail-ocp-mt = 加重誅罰 { $n }（{ $k } 回目の被弾）が MT に頭割りされていない。
# P4:1710
tea-p4-death-op = { $who } は { $target } への誅罰を受けた。
# P4:2054
tea-p4-death-house-arrest = { $who }：接近強制命令のテザーが { $dist } y に伸びた（{ $max } 以下）。
# P4:2058
tea-p4-death-restraining = { $who }：接近禁止命令のテザーが { $dist } y しかない（{ $min } 以上）。
# P4:2080
tea-p4-death-jjump = { $who } は { $target } へのジャスティスジャンプを受けた。
# P4:2149
tea-p4-death-radiant = { $who } は拝火の秘蹟を受けた（分身から { $dist } y、内側の半径 { $inner }）。
# P4:2260
tea-p4-death-aj = { $who } は聖なる大審判を受けた（{ $wave } 波目）。
# P4:2275
tea-p4-fail-ig = { $who } は連帯刑 { $n } の頭割りを外した。

## パックのオプション（ユーザー判断 2026-12-02 R9; Godot control_menu.gd:170-171）
tea-option-lc-numbers-aid = 持続するリミッターカット番号（練習補助）
tea-option-lc-numbers-aid-desc = ゲームの数字エフェクトが表示されていても、シミュレータ独自のリミッターカット番号を機構の間ずっと頭上に表示し続ける（P2 リミッターカット、P3 次元断絶）。
tea-option-show-clone-text = P4 分身の上のテキスト（練習補助）
tea-option-show-clone-text-desc = P4 の各未来投影の上に、その分身が何を求めているか（言葉が明らかになるたびに）を表示する。

tea-choice-p4-ig1-target = 連帯刑1：頭割りの対象
tea-choice-p4-ig2-target = 連帯刑2：頭割りの対象
tea-p4-fail-ig-no-target = 連帯刑 { $n } に生存中の対象がいませんでした。
