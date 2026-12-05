# シミュレーションの共通テキスト、日本語（06-i18n.md §3.1）。en.ftl と同じキーと変数。
# 語彙: 零式の一般的な用語（頭割り、散開、タンク強攻撃、ワイプ）。MT/OT/H1/H2/M1/M2/R1/R2 は変えない。

## 役割名
role-t1 = タンク1
role-t2 = タンク2
role-h1 = ヒーラー1
role-h2 = ヒーラー2
role-m1 = 近接1
role-m2 = 近接2
role-r1 = 遠隔1
role-r2 = 遠隔2

## 役割の短い表記（選択肢のラベル）
role-short-t1 = MT
role-short-t2 = OT
role-short-h1 = H1
role-short-h2 = H2
role-short-m1 = M1
role-short-m2 = M2
role-short-r1 = R1
role-short-r2 = R2

## 失敗の一覧
fail-death = 死亡: { $reason }
fail-hit-with-vuln = { $who }（{ $vuln } の状態で { $spell } を被弾）
fail-hit-by-n = { $who } が { $spell } を { $count } 回被弾
fail-deathwall = { $who } が死の壁に触れた。
fail-hit-foreign = { $who }（別のプレイヤーを狙った { $spell } を被弾）
fail-stack-too-small = { $who }（{ $spell } の頭割りが { $count } 人、{ $min } 人必要）

## 死の壁に表示されるノード名
node-name-bot = { $role }（Bot）
node-name-human = プレイヤー

## 機構の終了
end-clean = 機構クリア。
end-over = 機構終了: ミス { $count } 件。

## 方位
compass-n = 北
compass-ne = 北東
compass-e = 東
compass-se = 南東
compass-s = 南
compass-sw = 南西
compass-w = 西
compass-nw = 北西

## 選択肢
choice-random = ランダム

## エンジンが付与する NPC 名
game-name = { $name }
npc-helper = ヘルパー
