# Russian glossary (ru)

Decisions for the Russian catalog, `app/src/locales/ru/messages.po`.
Terms follow the Russian edition of SketchUp wherever it has an equivalent,
so people coming from SketchUp recognize the tools. Places where this catalog
departs from SketchUp on purpose are listed under
"Deliberate departures from SketchUp" below.

## Register

- Imperative, no polite filler: «Щёлкните грань», «Введите расстояние», not
  «Пожалуйста, щёлкните». Prompts read as short instructions, not sentences.
- Address is informal-plural, and the pronoun is omitted: «Сохраните модель»,
  not «Вы должны сохранить модель».
- Sentence case for labels and buttons: «Сохранить как», «Открыть модель».
- Quotation marks are Russian «ёлочки», nested ones are „лапки“.
- Ellipsis is the single character «…», closed up to the preceding word.
- Key names use the labels printed on a Russian keyboard or on the key itself:
  Shift, Ctrl, Alt, Esc, Enter, Tab, Delete, Пробел. Combinations are written
  without spaces: `Ctrl+щелчок`, `Alt+щелчок`, `Shift+щелчок`.
- Click vocabulary: the verb is «щёлкните», the noun is «щелчок»; `double-click`
  is «двойной щелчок», `right-click` is «правый клик», `drag` is «перетащите».
- The letter «ё» is always written in the catalog, in every word where it
  belongs: «включён», «удалён», «ещё», «трёхмерный».

## Tools

| English | Russian |
| --- | --- |
| Select | Выбрать |
| Line | Линия |
| Rectangle | Прямоугольник |
| Circle | Окружность (инструмент) / Круг (фигура) |
| Polygon | Многоугольник |
| Arc | Дуга |
| Arc completion: Pie / Segment | Сектор / Сегмент |
| Push/Pull | Выдавить |
| Follow Me (Sweep) | Ведение |
| Offset | Смещение |
| Move | Переместить |
| Rotate | Повернуть |
| Scale | Масштаб (инструмент); «масштабирование» — процесс в подсказках и ошибках |
| Flip | Отразить |
| Eraser | Ластик |
| Paint / Paint Bucket | Заливка |
| Tape Measure | Рулетка |
| Orbit | Вращение вида |
| Pan | Сдвиг вида |
| Zoom | Масштаб вида |
| Isometric (Iso) | Изометрия |
| Loft | По сечениям |
| Skin | Обтяжка |
| Shell | Оболочка |
| Explode | Разъединить |

## Other UI terms

| English | Russian |
| --- | --- |
| Shop Mode | Режим мастерской |
| Model Health | Состояние модели |
| Easting / Northing (grid coordinates) | Восток / Север |

## Model vocabulary

| English | Russian |
| --- | --- |
| Solid | тело |
| Face | грань |
| Edge | ребро |
| Vertex | вершина |
| Group | Группа |
| Component / instance | Компонент / экземпляр |
| Tag | Тег |
| Scene | Сцена |
| Material | материал |
| Texture | текстура |
| Inference / snap | Привязка |
| Bounding box | габаритный бокс |
| Boolean | булева операция |
| Library | библиотека |
| Library item | элемент библиотеки |
| Items (library contents) | Элементы |

## Plugin terms

| English | Russian |
| --- | --- |
| Plugin | плагин |
| Hew plugin list | список плагинов Hew |
| Permission (a plugin's) | разрешение |
| Sandbox | песочница |
| Developer mode / developer folder | режим разработчика / папка разработчика |
| Install / Uninstall (a plugin) | Установить / Удалить |
| Update / Roll back | Обновить / Откатить |
| Turn on / Turn off | включить / выключить |
| Blocked (by the plugin list) | заблокирован |
| Held back by Hew | приостановлен Hew |
| Activity (a plugin's) | История |
| Console | Консоль |
| Command (a plugin's) | команда |
| Package (.hewplugin) | пакет плагина |

## Deliberate departures from SketchUp

Each line names a term this catalog renders differently from SketchUp's
Russian edition, and why.

- **Solid → «тело».** SketchUp's Russian UI leans on «объект»; Hew's data model
  treats a solid as a first-class object, and «тело» is the word the
  solids-first documentation uses. «Объект» stays for the generic sense.
- **Items → «Элементы».** Everything in the Library is an «элемент» (элемент
  библиотеки): saved objects, components, materials and templates. «Проект» stays
  for the scene document itself, and things placed in the model are «деталь»,
  «группа» or «компонент».
- **Mend → «Исправление».** The tool closes small gaps in a solid. The
  English name is a verb; the Russian tool name is a noun, like the other tools.
- **Loft → «По сечениям».** The Russian CAD tradition for a solid through
  several profiles is «по сечениям»; SketchUp's «Loft» has no established
  Russian tool name.
- **Follow Me / Sweep → «Ведение».** SketchUp's Russian edition calls the tool
  «Следуй за мной»; the one-word «Ведение» fits buttons and matches the English
  catalog's "sweep" wording.
- **Explode → «Разъединить».** The command breaks a group or component into its
  separate parts; «Разъединить» says what happens without the destructive
  metaphor of «Взорвать».
- **Skin → «Обтяжка», Shell → «Оболочка».** The two commands do different
  things: Shell hollows a solid, Skin builds a solid through several shapes
  (the same as Loft). One Russian word for both hid the difference.
- **Shop Mode → «Режим мастерской».** It is the workshop (tablet) mode, not a
  store.
- **Third-party extension names are translated when they carry meaning:**
  `roundcorner` → «Скругление углов», `roundover` → «Скругление кромки»,
  `shape bender` → «Изгиб по кривой». Names that are brands or acronyms
  (`curviloft`, `fredocorner`, `fredoscale`) stay as they are.
- **Escape → Esc, ArrowDown → стрелка вниз.** The Russian UI names the key the
  way it is printed, not the way it is spelled in English.
