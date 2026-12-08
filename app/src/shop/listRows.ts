/**
 * The words on one row of a plugin's list in Shop Mode (M5 D41), shared by
 * the list's model (`plugins/sheetModel.ts`) and the sheet that draws it
 * (`ListSheet.tsx`). Numbers and a separator, no words.
 */

/** The second line of a row: "×n" when the quantity is above 1, then the
 *  detail, with a middle dot between them when both are there. */
export function rowSubtitle(row: { detail: string; qty: number | null }): string {
  const qty = row.qty !== null && row.qty > 1 ? `×${row.qty}` : ''
  if (qty === '') return row.detail
  return row.detail === '' ? qty : `${qty} · ${row.detail}`
}
