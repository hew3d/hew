# Japanese terminology

The new Japanese translations were drafted using AI and then reviewed by a human.

Status: Translation draft for review by nonasige（のなしげ）. Japanese is not yet
shipped. This glossary follows the public SketchUp 2024 Japanese quick-reference
card for familiar tool names, while describing Hew-specific behavior in context.
It does not claim that every term below is an official SketchUp label.

## References and style

- [SketchUp 2024 Japanese quick-reference card](https://download.sketchup.com/QRC2024/QRC2024-SU-Windows-ja.pdf)
  is the version-specific terminology reference. Its Windows shortcuts are not
  copied into Hew's macOS interface; existing runtime shortcuts stay unchanged.
- [SketchUp Japanese Solid Tools guide](https://help.sketchup.com/ja-jp/sketchup/modeling-complex-3d-shapes-solid-tools)
  corroborates 結合 / 減算 / 交差. The online guide may describe a newer version.
- Prior IngeTrazo translation experience informs wording consistency and context
  review. Hew semantics and the references above take precedence over matches
  from another application's catalog.
- Use short labels and polite, direct instructions. Do not insert spaces between
  Japanese text and Latin placeholders unless needed for readability. Preserve
  file extensions, identifiers, interpolation names, markup and shortcut values.
- Keep ICU plural structure with an `other` branch for Japanese. Never translate
  variable names or remove a variable merely because Japanese has one plural form.
- Translate complete messages, not user-created names, paths or diagnostic values.
  Leave a message empty when a safe translation requires a source-context change.

## Modeling and navigation

| English | Japanese | Context / rationale |
| --- | --- | --- |
| Select | 選択 | Tool and action. |
| Line / Edge | 線 / エッジ | Line is the drawing tool or a drawn line; Edge is a topology edge. |
| Face / Vertex | 面 / 頂点 | Modeling entities. |
| Rectangle / Circle / Arc | 長方形 / 円 / 円弧 | Tool names and drawn shapes. |
| Polygon | ポリゴン | Matches the 2024 reference; not a mesh face synonym. |
| Pie / Segment | 扇形 / 弓形 | Arc completion modes; Segment is not セグメント in this context. |
| Segments | セグメント | Curve approximation count. |
| Push/Pull | プッシュ／プル | The slash is standardized for Japanese display copy. |
| Follow Me | フォローミー | Sweep tool; not a collaboration-follow mode. |
| Offset | オフセット | Tool and geometric displacement. |
| Move / Rotate / Scale | 移動 / 回転 / 尺度 | Scale as a tool follows the 2024 reference. |
| Scale (print) | 縮尺 | Distinct from the Scale tool. |
| Factor / Scale factor | 倍率 | Numeric multiplier. |
| Tape Measure | メジャー | Short display form of the reference's メジャー ツール. |
| Protractor / Dimension | 分度器 / 寸法 | Tool names. |
| Paint / Material | ペイント / マテリアル | Short tool label; actual coating material. |
| Orbit / Pan / Zoom | オービット / パン / ズーム | Camera controls. |
| Zoom Extents / Zoom Window | 全体を表示 / 範囲を指定してズーム | Explain the action instead of implying a separate window. |
| Position Camera / Look Around / Walk | カメラを配置 / 見回す / ウォーク | Camera tools. |
| Guide / Guide point | ガイド / ガイド点 | Construction aids; keep distinct from user documentation. |
| Inference / Snap | 推定 / スナップ | Use 推定スナップ when both apply. |
| Profile | 輪郭 | Sweep/extrusion cross-section; not the silhouette-edge Profiles setting. |
| Sweep | スイープ | Move a profile along a path. |
| Union / Subtract / Intersect | 結合 / 減算 / 交差 | Solid boolean tools; use explanatory prose for the volume result. |
| Intersection | 交点 | Inference point, distinct from the boolean tool. |
| Group / Ungroup | グループ / グループを解除 | Group is also used as a noun in shared catalog messages. |
| Make Component / Explode | コンポーネントを作成 / 分解 | Existing entities and action IDs remain unchanged. |
| Make Unique | 独立したコンポーネントにする | Explains that the instance receives its own definition. |
| Instance / Definition | インスタンス / 定義 | Shared component structure; never substitute a user name. |
| Section Plane / Section Cut | 断面平面 / 断面表示 | Placement plane versus clipping visibility. |
| Tag / Outliner | タグ / アウトライナー | Visibility classification and hierarchy panel. |

## Hew-specific distinctions

| English | Japanese | Context / rationale |
| --- | --- | --- |
| Solid | ソリッド | A closed 3D volume, never ベタ塗り (a different IngeTrazo display context). |
| Watertight | 水密 | No open boundary; describe the condition rather than silently repairing geometry. |
| Open shape / Opening | 開いた形状 / 開口部 | Open does not mean the File > Open action here. |
| Flat panel / Curved sheet | 平らなパネル / 曲面シート | A modeling face/surface, not a UI panel. |
| Keep as is / Kept | そのまま保持 / 保持済み | Leave an intentionally open shape unchanged and dismiss it from health suggestions. |
| Make Solid / Model Health | ソリッドを作成 / モデルの健全性 | Hew's explicit conversion and inspection workflows. |
| Rejoin / Split shapes | 再結合 / 分かれた形状 | Imported pieces that belonged together; not group membership. |
| Imprint | 面上のスケッチ / 刻み込み | Use the former for editing an attached drawn shape, the latter for the geometric operation. |
| Tool rail / Tray | ツールバー / トレイ | Left tool list versus right panels. |
| Contextual Dock | コンテキストドック | Selection-dependent actions near the viewport. |
| Shop Mode | 作業場モード | Touch viewer for checking models at the workbench. |
| Cut list | 部材表 | Parts and dimensions; not a list of slicing operations. |
| Library / Collection | ライブラリ / コレクション | Saved items and their organization. |
| System default | システムの既定 | Follow the OS language when shipped; explicit preferences remain intact. |
| Back | 戻る / 背面 | Use 背面 for the view context and 戻る for navigation, including the viewer button. |
| Linked copy / Independent copy | リンクされたコピー / 独立したコピー | Edits propagate only to linked copies. |
| Fillet / Chamfer | フィレット / 面取り | Rounded versus flat edge treatment. |
| Loft / Rail | ロフト / レール | Cross sections and the paths guiding their alignment. |
| Mend / Rejoin | 修復 / 再結合 | Repair mesh defects versus reconnect separated pieces. |
| Source | 配布元 | A provider of Library items. |
| Plugin | プラグイン | An extension installed from the Library. |
