# Arabic glossary (ar)

Decisions for the Arabic catalog, `app/src/locales/ar/messages.po`.
The catalog was contributed with its wording already settled, so this
file records that wording and extends it. New terms follow the same
choices; where the contributor used two words for one thing, the more
frequent one is listed here. Modern Standard Arabic throughout.

## Register

- Menu items and buttons use the verbal noun (`حفظ`, `فتح`,
  `إضافة مصدر`). Tool prompts and instructions use the imperative
  (`انقر الوجه`, `اسحب لتغيير الحجم`). Status text uses the passive
  (`تم الحفظ`, `لم يُحدَّث`).
- Ellipsis is the single character `…`, attached to the word
  (`فتح…`). The Arabic comma `،` and semicolon `؛` are used in running
  text; the colon and the question mark stay as they are in the source
  and are written after the word with no space before them.
- Quotation marks follow the source: straight and curly quotes stay as
  they are, and names of menu commands inside a sentence use guillemets
  (`«الإبلاغ عن خطأ»`).
- Western digits (`0`–`9`) everywhere; the app forces Latin numerals.
- Key names, file extensions, units, and product and format names stay
  in Latin: Hew, SketchUp, STEP, STL, glTF, Shift, Ctrl, Esc, Enter,
  `mm`, `.hew`.
- Counts use all six CLDR plural categories. Two takes the dual:
  `وجهان` where the count stands alone as a label, `وجهين` after a verb
  or a preposition. Three to ten take the plural (`أوجه`), eleven to
  ninety-nine the singular accusative (`وجهًا`), and one and every other
  count the bare singular (`وجه`).

## Tools

| English | Arabic |
| --- | --- |
| Select | تحديد |
| Line | خط |
| Rectangle | مستطيل |
| Circle | دائرة |
| Polygon | مضلّع |
| Arc | قوس |
| Arc completion: Pie / Segment | قطاع / شريحة |
| Push/Pull | دفع/سحب |
| Follow Me | تتبّع |
| Offset | إزاحة |
| Move | تحريك |
| Rotate | تدوير |
| Scale | تحجيم |
| Flip | قلب |
| Eraser | الممحاة |
| Paint | الطلاء |
| Tape Measure | شريط القياس |
| Protractor | منقلة |
| Dimension | بعد |
| Text / 3D Text | نص / نص ثلاثي الأبعاد |
| Section Plane | مستوى المقطع |
| Section Cut | قَطْع المقطع |
| Axes / Drawing Axes | المحاور / محاور الرسم |
| Orbit | دوران |
| Pan | تحريك العرض |
| Zoom / Zoom Extents / Zoom Window | تقريب/إبعاد / تقريب للحدود القصوى / نافذة تقريب |
| Position Camera / Look Around / Walk | تحديد موضع الكاميرا / نظرة حول / مشياً |
| Fly | طيران |
| Slice | تشريح |
| Fillet / Chamfer | تقويس / شطف |
| Shell / Hollow | قشرة / تجويف |
| Revolve | تدوير حول محور |
| Loft / Skin | توصيل / تغليف |
| Bend / Twist / Taper | ثني / لَيّ / تضييق تدريجي |
| Deform | تحوير |
| Smooth / Soften Edges | تنعيم / تليين الحواف |
| Edit Vertex | تحرير الرأس |
| Position Texture | تحديد موضع الخامة |
| Mirror | مرآة |
| Array along Path | مصفوفة على امتداد المسار |
| Project | إسقاط |

The Paint tool is `الطلاء`; what it does to a face or object is written
`طلاء وجه`, `طلاء كائن`. Rotate (`تدوير`) and Orbit (`دوران`) stay
distinct, and `تقويس` (round an edge) is never used for turning.

## One English word, two Arabic words

Some English labels are a command in one place and a name in another.
The source gives each sense its own entry (a `msgctxt` in the catalog),
so each gets its own word:

| English | Where | Arabic |
| --- | --- | --- |
| Group | the command (menu, dock, undo) | تجميع |
| Group | the kind of thing (Object Info, unnamed group) | مجموعة |
| Paint | the tool | الطلاء |
| Paint | the action (Library button, undo) | طلاء |
| Back | the button that goes back | رجوع |
| Back | the camera view | الخلف |
| Center | the Print button that centers the model | توسيط |
| Center | the snap point of a circle or arc | المركز |
| Lock (item) | lock a part or group in place | قفل |
| Lock (axis) | pin an axis while drawing | تثبيت |

## Objects and concepts

| English | Arabic |
| --- | --- |
| solid (noun) | مجسّم مصمت |
| solid (adjective, "is solid") | مصمت |
| Make Solid | تحويل إلى مجسّم مصمت |
| face / edge / vertex | وجه / حافة / رأس |
| sketch | رسم تخطيطي |
| shape | شكل |
| object | كائن |
| group / ungroup | مجموعة / فك التجميع |
| component / instance / definition | مكوّن / نسخة / تعريف |
| Make Unique | إنشاء نسخة فريدة |
| Explode | تفكيك |
| linked copy / independent copy | نسخة مرتبطة / نسخة مستقلة |
| Unlink | إلغاء الارتباط |
| Detach / Detached | فصل / منفصل |
| guide (line, point) | خط إرشادي، نقطة إرشادية |
| inference / snap | استدلال / التقاط |
| Measurements box | مربع القياسات |
| tag | وسم |
| Outliner | شجرة الكائنات |
| Scene | مشهد |
| Union / Subtract / Intersect | اتحاد / طرح / تقاطع |
| boolean | منطقي |
| sweep / profile / path | كنس / مقطع / مسار |
| rail (loft) | مسار توجيه |
| opening (in a shape) | فتحة |
| gap | فجوة |
| zero-area face | وجه بلا مساحة |
| degenerate face | وجه منحلّ |
| paper-thin overlap | تداخل رقيق كالورقة |
| flat panel / curved sheet | لوح مسطح / صفيحة منحنية |
| Mend / Rejoin | ترميم / إعادة الضم |
| Lock / Unlock / Locked | قفل / إلغاء القفل / مقفل |
| Library / Library item | المكتبة / عنصر المكتبة |
| Source / Catalog | مصدر / الكتالوج |
| part (a thing in the model) | قطعة |
| update (a part or a source) | تحديث |
| update (a new version of Hew) | تحديث |
| release notes | ملاحظات الإصدار |
| Model Health | سلامة النموذج |
| Purge Unused | تنظيف غير المستخدم |
| Object Info / Model Info | معلومات الكائن / معلومات النموذج |
| tray / panel | الدرج / لوحة |
| tool rail | شريط الأدوات |
| Contextual Dock | شريط الإجراءات |
| Command Palette | لوحة الأوامر |
| Shop Mode | وضع الورشة |
| cut list | قائمة القطع |
| X-ray / Wireframe | أشعة سينية / هيكل سلكي |
| Parallel Projection / Perspective | إسقاط متوازٍ / منظور |
| Report Bug / Sent Reports | الإبلاغ عن خطأ / التقارير المرسلة |
| texture / material | خامة / مادة |
| segment (of a circle's facets) | شريحة |
| built-in / bundled | مدمج / مضمّن |

## Plugins

A plugin is `إضافة` and takes feminine agreement (`متوقفة`, `مثبّتة`).

| English | Arabic |
| --- | --- |
| plugin / plugins | إضافة / الإضافات |
| Install / Uninstall | تثبيت / إلغاء التثبيت |
| Turn On / Turn Off (a plugin) | تشغيل / إيقاف |
| turned on / turned off | مشغّلة / موقوفة |
| developer mode on / off | مفعّل / معطّل |
| Stopped / Running | متوقفة / قيد التشغيل |
| Roll back / Go back | الرجوع |
| Update / Review | تحديث / مراجعة |
| permission | إذن (أذونات) |
| Allow | سماح |
| sandbox | بيئة معزولة |
| developer mode / developer folder | وضع المطوّر / مجلد المطوّر |
| Hew plugin list | قائمة إضافات Hew |
| listed / installed (counts) | المدرجة / المثبّتة |
| blocked (by the list) | محظورة |
| held back | معلّقة |
| plugin package | حزمة إضافة |
| window / panel | نافذة / لوحة |
| Activity / Console / Overview | النشاط / وحدة التحكم / نظرة عامة |
| Toolbars | أشرطة الأدوات |
| clipboard | الحافظة |
| publisher or author | المؤلف |
| portrait / landscape | رأسي / أفقي |

A path or address inside an Arabic sentence is wrapped in the isolate
characters U+2068 and U+2069 so it keeps its own direction, and a file
extension with a leading dot gets U+200E before the dot.

## Command-palette keywords

Lowercase entries in `registry.ts` and `curveEntries.ts` are search
keywords. They are translated into the Arabic words a person would type;
English tool names still match, as LOCALIZATION.md describes. Names of
SketchUp extensions (Curviloft, Fredo Scale, Round Corner, Shape
Bender) and file extensions stay as they are.
