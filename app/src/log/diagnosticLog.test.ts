import { describe, it, expect, beforeEach, vi } from 'vitest'
import * as LogStore from './LogStore'
import * as Diag from './diagnosticLog'

beforeEach(() => {
  LogStore.clear()
  Diag.unbridgeLogStore()
  Diag.clear()
  Diag.setFileLogging(false)
})

describe('diagnosticLog', () => {
  it('keeps the record that opened a long run of identical kernel ops in the report window (KB-38)', () => {
    // The report bundle keeps the last 200 records. A batch that repeats one
    // kernel op thousands of times must not push the record that started it
    // out of that window.
    Diag.ingestKernel(JSON.stringify({ seq: 1, corr: 3, level: 'INFO', target: 'kernel::op', fields: { op: 'open_skp' } }))
    for (let i = 0; i < 300; i++) {
      Diag.ingestKernel(JSON.stringify({ seq: 2 + i, corr: 3, level: 'INFO', target: 'kernel::op', fields: { op: 'cap_rims' } }))
    }
    Diag.ingestKernel(JSON.stringify({ seq: 302, corr: 3, level: 'ERROR', target: 'kernel::op', fields: { message: 'recursive use of an object' } }))
    const recs = Diag.getRecords()
    const window = Diag.reportWindow(recs, 200)
    expect(Diag.toNDJSON(window)).toContain('open_skp')
    expect(Diag.toNDJSON(window)).toContain('recursive use of an object')
    expect(window.map((r) => r.fields.op ?? r.fields.message)).toEqual([
      'open_skp',
      'cap_rims',
      'cap_rims',
      'recursive use of an object',
    ])
    expect(window[1].fields.repeated).toBe(300)
    expect(Diag.getRecords().length).toBe(302)
  })

  describe('reportWindow', () => {
    const ing = (seq: number, op: string, level = 'INFO'): void =>
      Diag.ingestKernel(JSON.stringify({ seq, corr: 1, level, target: 'kernel::op', fields: { op } }))

    it('collapses a run to its first record (with the count) and its last record', () => {
      ing(1, 'a')
      for (let i = 0; i < 5; i++) ing(2 + i, 'b')
      ing(7, 'c')
      const w = Diag.reportWindow(Diag.getRecords(), 200)
      expect(w.map((r) => r.fields.op)).toEqual(['a', 'b', 'b', 'c'])
      expect(w[1].fields.repeated).toBe(5)
      expect(w[2].fields.repeated).toBeUndefined()
      const [seqA, seqB] = [w[1].seq, w[2].seq]
      if (seqA === null || seqB === null) throw new Error('kernel records carry a seq')
      expect(seqA).toBeLessThan(seqB)
    })

    it('leaves runs of one or two untouched', () => {
      ing(1, 'a')
      ing(2, 'a')
      ing(3, 'b')
      const w = Diag.reportWindow(Diag.getRecords(), 200)
      expect(w.map((r) => r.fields.op)).toEqual(['a', 'a', 'b'])
      expect(w.every((r) => r.fields.repeated === undefined)).toBe(true)
    })

    it('keeps exactly the newest `limit` entries when more distinct records exist', () => {
      for (let i = 0; i < 250; i++) ing(i + 1, `op${i}`)
      const w = Diag.reportWindow(Diag.getRecords(), 200)
      expect(w.length).toBe(200)
      expect(w[0].fields.op).toBe('op50')
      expect(w[199].fields.op).toBe('op249')
    })

    it('never starts on the closing record of a collapsed run', () => {
      // 4 distinct, a run of 5 (2 entries), 3 distinct => 9 entries.
      for (let i = 0; i < 4; i++) ing(i + 1, `x${i}`)
      for (let i = 0; i < 5; i++) ing(5 + i, 'run')
      for (let i = 0; i < 3; i++) ing(10 + i, `y${i}`)
      // limit 4 would start on the run's closing record (entry index 5).
      const w = Diag.reportWindow(Diag.getRecords(), 4)
      expect(w.map((r) => r.fields.op)).toEqual(['y0', 'y1', 'y2'])
      // limit 5 starts on the run's opener: marker kept.
      const w5 = Diag.reportWindow(Diag.getRecords(), 5)
      expect(w5.map((r) => r.fields.op)).toEqual(['run', 'run', 'y0', 'y1', 'y2'])
      expect(w5[0].fields.repeated).toBe(5)
    })
  })

  describe('ingestKernel', () => {
    it('parses a kernel LogRecord JSON string into a DiagRecord', () => {
      const json = JSON.stringify({
        seq: 41,
        corr: 7,
        level: 'INFO',
        target: 'kernel::op',
        fields: { op: 'extrude_region', distance: 2.0 },
      })
      Diag.ingestKernel(json)
      const recs = Diag.getRecords()
      expect(recs).toHaveLength(1)
      expect(recs[0].source).toBe('kernel')
      expect(recs[0].seq).toBe(41)
      expect(recs[0].corr).toBe(7)
      expect(recs[0].level).toBe('INFO')
      expect(recs[0].target).toBe('kernel::op')
      expect(recs[0].fields).toEqual({ op: 'extrude_region', distance: 2.0 })
      expect(typeof recs[0].id).toBe('number')
      expect(typeof recs[0].t).toBe('number')
    })

    it('handles a null corr (outside any gesture)', () => {
      Diag.ingestKernel(
        JSON.stringify({ seq: 1, corr: null, level: 'TRACE', target: 'inference::resolve', fields: {} }),
      )
      expect(Diag.getRecords()[0].corr).toBeNull()
    })

    it('drops malformed JSON rather than throwing', () => {
      expect(() => Diag.ingestKernel('not json')).not.toThrow()
      expect(Diag.getRecords()).toHaveLength(0)
    })

    it('assigns monotonically increasing sink ids across ingests', () => {
      Diag.ingestKernel(JSON.stringify({ seq: 1, corr: null, level: 'INFO', target: 't', fields: {} }))
      Diag.ingestKernel(JSON.stringify({ seq: 2, corr: null, level: 'INFO', target: 't', fields: {} }))
      const recs = Diag.getRecords()
      expect(recs[1].id).toBeGreaterThan(recs[0].id)
    })
  })

  describe('ring buffer bounding', () => {
    it('drops oldest records once over the cap', () => {
      // Use logUi (cheap, no JSON parse) to push many records quickly.
      const CAP = 50_000
      for (let i = 0; i < CAP + 10; i++) {
        Diag.logUi('test', 'INFO', { i })
      }
      const recs = Diag.getRecords()
      expect(recs).toHaveLength(CAP)
      // The oldest 10 were dropped; the first remaining record is i === 10.
      expect(recs[0].fields.i).toBe(10)
      expect(recs[recs.length - 1].fields.i).toBe(CAP + 9)
    })
  })

  describe('bridgeLogStore', () => {
    it('ingests a LogStore append as a ui record', () => {
      Diag.bridgeLogStore()
      LogStore.append('warn', 'tool', 'something happened')
      const recs = Diag.getRecords()
      expect(recs).toHaveLength(1)
      expect(recs[0].source).toBe('ui')
      expect(recs[0].seq).toBeNull()
      expect(recs[0].level).toBe('WARN')
      expect(recs[0].target).toBe('tool')
      expect(recs[0].fields).toEqual({ message: 'something happened' })
    })

    it('does not double-ingest on repeated notify (subscribe delivers full array)', () => {
      LogStore.append('info', 'src', 'pre-existing')
      Diag.bridgeLogStore() // subscribe() delivers the full current array immediately
      expect(Diag.getRecords()).toHaveLength(1)

      LogStore.append('info', 'src', 'second')
      // The second notify delivers [pre-existing, second]; only "second" is new.
      expect(Diag.getRecords()).toHaveLength(2)
      expect(Diag.getRecords()[1].fields.message).toBe('second')
    })

    it('is idempotent — calling it twice does not double-subscribe', () => {
      Diag.bridgeLogStore()
      Diag.bridgeLogStore()
      LogStore.append('info', 'src', 'once')
      expect(Diag.getRecords()).toHaveLength(1)
    })
  })

  describe('gesture correlation', () => {
    it('beginGesture sets the shared corr, picked up by subsequent ui records', () => {
      const fakeBegin = vi.fn(() => 99n)
      const id = Diag.beginGesture(fakeBegin)
      expect(id).toBe(99n)
      expect(Diag.getCurrentCorr()).toBe(99)

      Diag.logUi('tool', 'INFO', { message: 'drag start' })
      const recs = Diag.getRecords()
      expect(recs[0].corr).toBe(99)
    })

    it('endGesture clears the shared corr', () => {
      const fakeBegin = vi.fn(() => 5n)
      const fakeEnd = vi.fn()
      Diag.beginGesture(fakeBegin)
      Diag.endGesture(fakeEnd)
      expect(fakeEnd).toHaveBeenCalledOnce()
      expect(Diag.getCurrentCorr()).toBeNull()

      Diag.logUi('tool', 'INFO', { message: 'after gesture' })
      expect(Diag.getRecords()[0].corr).toBeNull()
    })
  })

  describe('toNDJSON', () => {
    it('round-trips: each line parses back to an equivalent record', () => {
      Diag.ingestKernel(
        JSON.stringify({ seq: 1, corr: 2, level: 'INFO', target: 'kernel::op', fields: { op: 'push_pull' } }),
      )
      Diag.logUi('app', 'INFO', { message: 'hello' })

      const ndjson = Diag.toNDJSON()
      const lines = ndjson.split('\n')
      expect(lines).toHaveLength(2)

      const parsed = lines.map((l) => JSON.parse(l))
      expect(parsed[0].source).toBe('kernel')
      expect(parsed[0].fields.op).toBe('push_pull')
      expect(parsed[1].source).toBe('ui')
      expect(parsed[1].fields.message).toBe('hello')
    })

    it('serialises an empty ring as an empty string', () => {
      expect(Diag.toNDJSON()).toBe('')
    })
  })

  describe('installKernelDrain', () => {
    it('calls init_logging then registers the drain callback', () => {
      const initLogging = vi.fn()
      let registered: ((json: string) => void) | null = null
      const setLogDrain = vi.fn((cb: (json: string) => void) => {
        registered = cb
      })

      Diag.installKernelDrain(initLogging, setLogDrain)

      expect(initLogging).toHaveBeenCalledWith('info')
      expect(setLogDrain).toHaveBeenCalledOnce()
      expect(registered).not.toBeNull()

      // Simulate the kernel invoking the registered drain callback.
      registered!(JSON.stringify({ seq: 1, corr: null, level: 'INFO', target: 'kernel::op', fields: {} }))
      expect(Diag.getRecords()).toHaveLength(1)
      expect(Diag.getRecords()[0].source).toBe('kernel')
    })
  })

  describe('clear', () => {
    it('empties the ring buffer', () => {
      Diag.logUi('a', 'INFO', {})
      Diag.clear()
      expect(Diag.getRecords()).toHaveLength(0)
    })
  })
})
