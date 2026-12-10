# 抽出ツールのテキスト（コマンドラインとウィンドウ）。キーは en.ftl と同じ。
lang-name = 日本語

window-title = xivsim - 抽出
intro = 公開パックに必要なファイルをゲームからコピーし、パックの隣（extracted/ フォルダー）に置きます。ゲームもパックも変更されません。
step-game = 1. ゲームフォルダー
step-packs = 2. 補完するパック
browse = 参照…
game-hint = FINAL FANTASY XIV のフォルダーをここに貼り付けてください
game-found = ゲームが見つかりました：{ $path }（バージョン { $version }）
game-not-found = ゲームを自動で見つけられませんでした。フォルダー（game/sqpack があるもの）を指定してください。
game-wrong = このフォルダーにはゲームがありません。game/sqpack/ffxiv があるフォルダーを選んでください。
no-pack = プログラムの隣に公開パックがありません。.xpk ファイルを追加してください（ウィンドウへのドロップも可）。
add-pack = パックを追加…
extract = 抽出する
layer-done = { $id }：{ $files } ファイル、{ $mib } MiB -> { $dir }
changed = { $count } 個のファイルがパックのものと異なります（ゲームのバージョン違い）。そのまま使用します。
missing = { $count } 個のファイルがゲームにありません。一部のグラフィックが表示されません（パックの更新が必要です）。
details = 詳細（{ $id }）
all-done = 完了しました。シミュレーターを起動できます。
stopped = 抽出が予期せず停止しました。

usage-line = 使い方：xivsim-extract [--game <ゲームフォルダー>] [--out <フォルダー>] [--threads N] [--lang en|fr|de|ja] [<pack.xpk | パックフォルダー>...]
usage-about = FINAL FANTASY XIV のインストール先から公開パックに必要なゲームファイルを読み取り、パックの隣の extracted/<パックID>/ に書き出します。パックは変更されません。
usage-defaults = パックを指定しない場合、プログラムの隣（と ./packs）のすべての .xpk を補完します。--game がない場合、前回のフォルダーと一般的なインストール先を試します。詳細：docs/tech/extract.md
error = エラー：{ $detail }
needs-value = { $option } には値が必要です
needs-number = --threads には 1 以上の数値が必要です
unknown-option = 不明なオプション { $option }
unknown-lang = 不明な言語 { $value }（en、fr、de、ja）
no-pack-given = パックの指定がなく、プログラムの隣にも ./packs にも .xpk がありません
ask-folder = ゲームフォルダー（空行で終了）：
game-line = ゲーム：{ $path }（バージョン { $version }）
pack-done = { $pack }：{ $seconds } 秒で完了
layer-line = { $id }：{ $files } ファイル、{ $mib } MiB -> { $dir }（書き込み { $written }、既存 { $kept }）
warn-changed = 警告：{ $count } 個のファイルがパック作成時のものと異なります（パック：ゲーム { $reference }、お使いのゲーム：{ $version }）。抽出して使用します。表示がおかしい場合はパックの作者に知らせてください。
warn-missing = 警告：パックの { $count } 個のファイルがゲームにありません（パック：ゲーム { $reference }、お使いのゲーム：{ $version }）。それらを使うグラフィックは表示されません。パックの更新が必要です。
item-changed = 差異あり { $path }
item-missing = なし { $path }
more-files = ... ほか { $count } 件（全一覧は { $file }）
unknown-version = 不明

err-no-game-there = { $path }：ここにゲームはありません。game/sqpack/ffxiv がある FINAL FANTASY XIV のインストールフォルダーを指定してください（例：「{ $example }」）。
err-no-game = 一般的な場所にゲームが見つかりません。--game <フォルダー>（game/sqpack/ffxiv があるもの）で指定してください。システムごとの場所は docs/tech/extract.md にあります。
err-not-a-pack = { $file }：{ $detail }（.xpk ファイルかパックフォルダーを指定してください）
err-old-public = { $pack }：この公開パックは古いバージョンの xivsim で作られていて、必要なゲームファイルの一覧がありません。新しいパックを入手してください。
err-no-list = { $pack }：このパックには抽出するゲームファイルの一覧がありません。抽出が必要なのは公開パックだけです。非公開パックはすでにファイルを含んでいます。
err-files-failed = { $count } 個のファイルを抽出できませんでした。最初のもの：{ $path }：{ $detail }
