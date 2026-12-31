/**
 * The embed's own words, and how it picks a language
 * (docs/design/model-viewer.md D29). The `<hew-viewer>` bundle cannot carry
 * lingui, so it keeps a table with one entry per shipped locale.
 * embedStrings.test.ts fails when a shipped locale lacks a key.
 *
 * Each locale is written out in full, with no spread from English: a missing
 * key must stay missing for the test to see it.
 */

import { SHIPPED_LOCALES, SOURCE_LOCALE, type ShippedLocale } from '../i18n/locales'
import type { EntityKind } from '../panels/nodeModel'
import type { ViewerStrings } from './chrome'

/** The table's keys. `{n}` stands for a part's number among its siblings. */
export interface EmbedStrings extends Omit<ViewerStrings, 'unnamed' | 'errorNewerAt' | 'errorSkpUnsupported'> {
  /** A SketchUp file the importer cannot read (design D24). */
  errorSkpUnsupported: string
  /** The button on the placeholder. */
  view3d: string
  unnamedObject: string
  unnamedGroup: string
  unnamedComponent: string
  unnamedSketch: string
  numberedObject: string
  numberedGroup: string
  numberedComponent: string
  numberedSketch: string
}

/* oxlint-disable lingui/no-unlocalized-strings -- this is the translation table itself */
export const EMBED_STRINGS: Record<ShippedLocale, EmbedStrings> = {
  en: {
    view3d: 'View in 3D',
    viewerLabel: '3D view of the model',
    loading: 'Loading…',
    empty: 'Nothing to show',
    xray: 'X-ray',
    fit: 'Fit',
    back: 'Back',
    retry: 'Try again',
    errorFetch: "This model couldn't be loaded.",
    errorNotHew: "This isn't a Hew or SketchUp file.",
    errorNewer: 'This model needs a newer Hew viewer.',
    errorDamaged: "This file is damaged and can't be shown.",
    errorTooLarge: 'This model is too large to show here.',
    errorWebgl: "3D isn't available in this browser.",
    errorSkpUnsupported: "This SketchUp file can't be shown. Saving it again from SketchUp usually fixes that.",
    unnamedObject: 'Object',
    unnamedGroup: 'Group',
    unnamedComponent: 'Component',
    unnamedSketch: 'Sketch',
    numberedObject: 'Object {n}',
    numberedGroup: 'Group {n}',
    numberedComponent: 'Component {n}',
    numberedSketch: 'Sketch {n}',
  },
  de: {
    view3d: 'In 3D ansehen',
    viewerLabel: '3D-Ansicht des Modells',
    loading: 'Wird geladen …',
    empty: 'Nichts anzuzeigen',
    xray: 'Röntgen',
    fit: 'Alles zeigen',
    back: 'Zurück',
    retry: 'Erneut versuchen',
    errorFetch: 'Dieses Modell konnte nicht geladen werden.',
    errorNotHew: 'Dies ist keine Hew- oder SketchUp-Datei.',
    errorNewer: 'Dieses Modell braucht einen neueren Hew-Viewer.',
    errorDamaged: 'Diese Datei ist beschädigt und kann nicht angezeigt werden.',
    errorTooLarge: 'Dieses Modell ist zu groß, um es hier anzuzeigen.',
    errorWebgl: '3D ist in diesem Browser nicht verfügbar.',
    errorSkpUnsupported:
      'Diese SketchUp-Datei kann nicht angezeigt werden. Oft hilft es, sie in SketchUp erneut zu speichern.',
    unnamedObject: 'Objekt',
    unnamedGroup: 'Gruppe',
    unnamedComponent: 'Komponente',
    unnamedSketch: 'Skizze',
    numberedObject: 'Objekt {n}',
    numberedGroup: 'Gruppe {n}',
    numberedComponent: 'Komponente {n}',
    numberedSketch: 'Skizze {n}',
  },
  ar: {
    view3d: 'عرض ثلاثي الأبعاد',
    viewerLabel: 'عرض ثلاثي الأبعاد للنموذج',
    loading: 'جار التحميل…',
    empty: 'لا يوجد ما يمكن عرضه',
    xray: 'أشعة سينية (X-ray)',
    fit: 'ملاءمة',
    back: 'رجوع',
    retry: 'حاول مجدداً',
    errorFetch: 'تعذّر تحميل هذا النموذج.',
    errorNotHew: 'هذا ليس ملف Hew أو SketchUp.',
    errorNewer: 'يحتاج هذا النموذج إلى عارض Hew أحدث.',
    errorDamaged: 'هذا الملف تالف ولا يمكن عرضه.',
    errorTooLarge: 'هذا النموذج أكبر من أن يُعرض هنا.',
    errorWebgl: 'ثلاثي الأبعاد غير متاح في هذا المتصفح.',
    errorSkpUnsupported: 'تعذّر عرض ملف SketchUp هذا. غالباً ما يحل المشكلة حفظه مجدداً من SketchUp.',
    unnamedObject: 'كائن',
    unnamedGroup: 'مجموعة',
    unnamedComponent: 'مكوّن',
    unnamedSketch: 'رسم تخطيطي',
    numberedObject: 'كائن {n}',
    numberedGroup: 'مجموعة {n}',
    numberedComponent: 'مكوّن {n}',
    numberedSketch: 'رسم تخطيطي {n}',
  },
  ru: {
    view3d: 'Просмотр в 3D',
    viewerLabel: '3D-просмотр модели',
    loading: 'Загрузка…',
    empty: 'Нечего показывать',
    xray: 'Рентген',
    fit: 'Вписать',
    back: 'Назад',
    retry: 'Повторить',
    errorFetch: 'Не удалось загрузить эту модель.',
    errorNotHew: 'Это не файл Hew или SketchUp.',
    errorNewer: 'Для этой модели нужна более новая версия просмотрщика Hew.',
    errorDamaged: 'Файл повреждён и не может быть показан.',
    errorTooLarge: 'Эта модель слишком велика, чтобы показать её здесь.',
    errorWebgl: '3D недоступно в этом браузере.',
    errorSkpUnsupported: 'Этот файл SketchUp не удаётся показать. Обычно помогает повторное сохранение в SketchUp.',
    unnamedObject: 'Объект',
    unnamedGroup: 'Группа',
    unnamedComponent: 'Компонент',
    unnamedSketch: 'Эскиз',
    numberedObject: 'Объект {n}',
    numberedGroup: 'Группа {n}',
    numberedComponent: 'Компонент {n}',
    numberedSketch: 'Эскиз {n}',
  },
  ja: {
    view3d: '3Dで表示',
    viewerLabel: 'モデルの3Dビュー',
    loading: '読み込み中…',
    empty: '表示するものがありません',
    xray: 'X線',
    fit: 'フィット',
    back: '戻る',
    retry: '再試行',
    errorFetch: 'このモデルを読み込めませんでした。',
    errorNotHew: 'HewまたはSketchUpのファイルではありません。',
    errorNewer: 'このモデルには新しいバージョンのHewビューアーが必要です。',
    errorDamaged: 'ファイルが破損しているため表示できません。',
    errorTooLarge: 'このモデルは大きすぎてここに表示できません。',
    errorWebgl: 'このブラウザーでは3D表示を利用できません。',
    errorSkpUnsupported: 'このSketchUpファイルは表示できません。多くの場合、SketchUpで保存し直すと解決します。',
    unnamedObject: 'オブジェクト',
    unnamedGroup: 'グループ',
    unnamedComponent: 'コンポーネント',
    unnamedSketch: 'スケッチ',
    numberedObject: 'オブジェクト{n}',
    numberedGroup: 'グループ{n}',
    numberedComponent: 'コンポーネント{n}',
    numberedSketch: 'スケッチ{n}',
  },
}
/* oxlint-enable lingui/no-unlocalized-strings */

/** What a table lacks: `locale.key` for each shipped locale and each key of
 *  the English entry that is absent or blank there, or whose `{n}` was lost
 *  or added. */
export function missingStrings(table: Partial<Record<string, Partial<EmbedStrings>>>): string[] {
  const english = table[SOURCE_LOCALE] ?? {}
  const keys = Object.keys(english) as (keyof EmbedStrings)[]
  const missing: string[] = []
  for (const locale of SHIPPED_LOCALES) {
    const entry = table[locale]
    if (entry === undefined || keys.length === 0) {
      missing.push(locale)
      continue
    }
    for (const key of keys) {
      const text = entry[key]
      if (typeof text !== 'string' || text.trim() === '' || text.includes('{n}') !== english[key]?.includes('{n}')) {
        missing.push(`${locale}.${key}`)
      }
    }
  }
  return missing
}

export interface EmbedLanguage {
  /** The table to read. */
  locale: ShippedLocale
  /** The tag that chose it, region kept: it decides how numbers are
   *  written. `en` when nothing matched. */
  tag: string
}

function canonicalTag(tag: string): string | null {
  try {
    return Intl.getCanonicalLocales(tag.trim())[0] ?? null
  } catch {
    return null
  }
}

/** The first of `candidates` (the element's `lang`, then the page's) whose
 *  primary subtag is a shipped locale, else English. */
export function resolveEmbedLanguage(...candidates: (string | null | undefined)[]): EmbedLanguage {
  for (const candidate of candidates) {
    if (candidate === null || candidate === undefined) continue
    const tag = canonicalTag(candidate)
    if (tag === null) continue
    const primary = tag.split('-')[0]
    const locale = SHIPPED_LOCALES.find((l) => l === primary)
    if (locale !== undefined) return { locale, tag }
  }
  return { locale: SOURCE_LOCALE, tag: SOURCE_LOCALE }
}

/** A table entry as the viewer takes it. */
export function viewerStringsFrom(strings: EmbedStrings): ViewerStrings {
  const unnamed: Record<EntityKind, { plain: string; numbered: string }> = {
    object: { plain: strings.unnamedObject, numbered: strings.numberedObject },
    group: { plain: strings.unnamedGroup, numbered: strings.numberedGroup },
    instance: { plain: strings.unnamedComponent, numbered: strings.numberedComponent },
    sketch: { plain: strings.unnamedSketch, numbered: strings.numberedSketch },
  }
  return {
    viewerLabel: strings.viewerLabel,
    loading: strings.loading,
    empty: strings.empty,
    xray: strings.xray,
    fit: strings.fit,
    back: strings.back,
    retry: strings.retry,
    errorFetch: strings.errorFetch,
    errorNotHew: strings.errorNotHew,
    errorNewer: strings.errorNewer,
    errorDamaged: strings.errorDamaged,
    errorTooLarge: strings.errorTooLarge,
    errorWebgl: strings.errorWebgl,
    errorSkpUnsupported: strings.errorSkpUnsupported,
    // `index` is the position itself, from 0; the label counts from 1.
    unnamed: (kind, index) =>
      index === null ? unnamed[kind].plain : unnamed[kind].numbered.replace('{n}', String(index + 1)),
  }
}
