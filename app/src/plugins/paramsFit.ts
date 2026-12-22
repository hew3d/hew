/**
 * Whether a call's params pass a plugin command's declared schema, for a
 * call the kernel checked against the version of the plugin that is being
 * replaced. Mirrors `check` in `crates/api/src/schema_check.rs`, over the
 * same keywords (registration refuses any other).
 */

type Json = unknown

const isObject = (v: Json): v is Record<string, Json> => typeof v === 'object' && v !== null && !Array.isArray(v)

const isType = (v: Json, type: unknown): boolean => {
  if (type === 'object') return isObject(v)
  if (type === 'array') return Array.isArray(v)
  if (type === 'string') return typeof v === 'string'
  if (type === 'number') return typeof v === 'number'
  if (type === 'integer') return Number.isInteger(v)
  if (type === 'boolean') return typeof v === 'boolean'
  return type === 'null' && v === null
}

const has = (o: object, key: string): boolean => Object.prototype.hasOwnProperty.call(o, key)

/** JSON equality: an object's key order does not count. */
const same = (a: Json, b: Json): boolean => {
  if (Array.isArray(a)) return Array.isArray(b) && a.length === b.length && a.every((v, i) => same(v, b[i]))
  if (isObject(a)) {
    const keys = Object.keys(a)
    return isObject(b) && keys.length === Object.keys(b).length && keys.every((k) => has(b, k) && same(a[k], b[k]))
  }
  return a === b
}

/** `value` against the bounds `min` and `max` name, when they are numbers. */
const within = (value: number, min: unknown, max: unknown): boolean =>
  !(typeof min === 'number' && value < min) && !(typeof max === 'number' && value > max)

export function paramsFit(schema: Json, value: Json): boolean {
  if (!isObject(schema)) return true
  const s = schema
  if (s.type !== undefined) {
    const types = Array.isArray(s.type) ? s.type : [s.type]
    if (!types.some((t) => isType(value, t))) return false
  }
  if (Array.isArray(s.enum) && !s.enum.some((o) => same(o, value))) return false
  if (has(s, 'const') && !same(s.const, value)) return false
  if (typeof value === 'number' && !within(value, s.minimum, s.maximum)) return false
  // Lengths count code points, as the kernel's `chars` does.
  if (typeof value === 'string' && !within([...value].length, s.minLength, s.maxLength)) return false
  if (Array.isArray(value)) {
    if (!within(value.length, s.minItems, s.maxItems)) return false
    if (s.items !== undefined && !value.every((item) => paramsFit(s.items, item))) return false
  }
  if (isObject(value)) {
    const props = isObject(s.properties) ? s.properties : {}
    if (Array.isArray(s.required) && !s.required.every((name) => typeof name !== 'string' || has(value, name))) return false
    for (const [name, member] of Object.entries(value)) {
      if (has(props, name)) {
        if (!paramsFit(props[name], member)) return false
      } else if (s.additionalProperties === false || !paramsFit(s.additionalProperties, member)) {
        return false
      }
    }
  }
  if (Array.isArray(s.oneOf) && s.oneOf.filter((o) => paramsFit(o, value)).length !== 1) return false
  return !(Array.isArray(s.anyOf) && !s.anyOf.some((o) => paramsFit(o, value)))
}
