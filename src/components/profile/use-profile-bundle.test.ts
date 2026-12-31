import i18next from 'i18next'
import { expect, it, vi } from 'vitest'

import type { BundleMemberView, ConflictEntry } from '@/services/bindings'

import {
  bundleSelectionState,
  conflictMessage,
  conflictRowKey,
  diffMembers,
  numberedMembers,
  selectableBundleProfiles,
  selectAllBundleProfiles,
  selectedBundleMembers,
  toggleBundleProfileSelection,
} from './use-profile-bundle'

vi.mock('@/services/cmds', () => ({
  deleteBundle: vi.fn(),
  getBundleConflicts: vi.fn(),
  getBundleView: vi.fn(),
  refreshBundle: vi.fn(),
  setBundleMembers: vi.fn(),
}))
vi.mock('@/services/mutate', () => ({ mutate: vi.fn() }))
vi.mock('@/services/notice-service', () => ({
  showNotice: {
    error: vi.fn(),
    info: vi.fn(),
    success: vi.fn(),
    warning: vi.fn(),
  },
}))
vi.mock('@/services/query-client', () => ({
  revalidateQuery: vi.fn(() => Promise.resolve()),
  useQuery: vi.fn(),
}))
const profile = (uid: string, name?: string): IProfileItem => ({
  uid,
  type: 'local',
  name: name ?? uid,
  file: null,
  updated: null,
})

const items: IProfileItem[] = [
  profile('normal-a'),
  profile('op2p-sub-alpha'),
  profile('normal-b'),
  profile('op2p-sub-beta'),
  profile('bundle-main'),
]

const viewMember = (uid: string, name = uid): BundleMemberView => ({
  uid,
  name,
  kind: 'remote',
})

interface BundleLocale {
  page: {
    details: { members: string; primary?: string }
    confirm: { create: { message: string }; overwrite: { message: string } }
    conflict: Record<string, string>
  }
  components: { primary?: string }
}

const bundleLocales = Object.fromEntries(
  Object.entries(
    import.meta.glob('../../locales/*/bundle.json', {
      eager: true,
      import: 'default',
    }) as Record<string, BundleLocale>,
  ).map(([file, bundle]) => [file.split('/').slice(-2, -1)[0], bundle]),
)

it('offers subscription cards as selectable members but not the bundle', () => {
  expect(selectableBundleProfiles(items).map((item) => item.uid)).toEqual([
    'normal-a',
    'op2p-sub-alpha',
    'normal-b',
    'op2p-sub-beta',
  ])
})

it('select-all picks every ordinary profile and at most one subscription in card order', () => {
  expect(selectAllBundleProfiles(items, new Set())).toEqual([
    'normal-a',
    'op2p-sub-alpha',
    'normal-b',
  ])
})

it('select-all keeps the selected subscription and returns profile order', () => {
  expect(
    selectAllBundleProfiles(items, new Set(['normal-b', 'op2p-sub-beta'])),
  ).toEqual(['normal-a', 'normal-b', 'op2p-sub-beta'])
})

it('refuses a second subscription without changing the selection', () => {
  const first = toggleBundleProfileSelection(
    new Set(['normal-a', 'op2p-sub-alpha']),
    'op2p-sub-beta',
  )
  expect(first.refused).toBe(true)
  expect([...first.selected].sort()).toEqual(['normal-a', 'op2p-sub-alpha'])
})

it('lets the selected subscription be deselected and replaced', () => {
  const deselected = toggleBundleProfileSelection(
    new Set(['op2p-sub-alpha']),
    'op2p-sub-alpha',
  )
  expect(deselected.refused).toBe(false)
  expect(deselected.selected.size).toBe(0)

  const replaced = toggleBundleProfileSelection(
    deselected.selected,
    'op2p-sub-beta',
  )
  expect(replaced.refused).toBe(false)
  expect([...replaced.selected]).toEqual(['op2p-sub-beta'])
})

it('toggling only changes membership and priority stays in profile card order', () => {
  let selected = new Set<string>()
  selected = toggleBundleProfileSelection(selected, 'normal-b').selected
  selected = toggleBundleProfileSelection(selected, 'normal-a').selected
  expect([...selected]).toEqual(['normal-b', 'normal-a'])
  expect(
    selectedBundleMembers(items, selected).map((member) => member.uid),
  ).toEqual(['normal-a', 'normal-b'])

  selected = toggleBundleProfileSelection(selected, 'normal-a').selected
  expect(
    selectedBundleMembers(items, selected).map((member) => member.uid),
  ).toEqual(['normal-b'])
  selected = toggleBundleProfileSelection(selected, 'normal-a').selected
  expect(
    selectedBundleMembers(items, selected).map((member) => member.uid),
  ).toEqual(['normal-a', 'normal-b'])
})

it('reports all only when every ordinary profile and one subscription are selected', () => {
  const selectable = selectableBundleProfiles(items)
  expect(bundleSelectionState(selectable, new Set())).toBe('none')
  expect(
    bundleSelectionState(selectable, new Set(['normal-a', 'op2p-sub-alpha'])),
  ).toBe('partial')
  expect(
    bundleSelectionState(
      selectable,
      new Set(['normal-a', 'normal-b', 'op2p-sub-alpha']),
    ),
  ).toBe('all')
  expect(
    bundleSelectionState(
      selectable,
      new Set(['normal-a', 'normal-b', 'op2p-sub-alpha', 'op2p-sub-beta']),
    ),
  ).toBe('partial')
})

it('derives members in card order with at most one subscription and ignores unresolved uids', () => {
  const selected = new Set([
    'normal-a',
    'normal-b',
    'op2p-sub-beta',
    'op2p-sub-alpha',
    'bundle-main',
    'missing-profile',
  ])
  expect(selectedBundleMembers(items, selected)).toEqual([
    { uid: 'normal-a', name: 'normal-a' },
    { uid: 'op2p-sub-alpha', name: 'op2p-sub-alpha' },
    { uid: 'normal-b', name: 'normal-b' },
  ])
})

it('follows dragged profile card order for selection and edit presets', () => {
  const reordered: IProfileItem[] = [
    items[2]!,
    items[1]!,
    items[0]!,
    items[3]!,
    items[4]!,
  ] // normal-b, op2p-sub-alpha, normal-a, op2p-sub-beta, bundle-main
  const toggled = new Set(['normal-a', 'normal-b', 'op2p-sub-alpha'])
  expect(
    selectedBundleMembers(reordered, toggled).map((member) => member.uid),
  ).toEqual(['normal-b', 'op2p-sub-alpha', 'normal-a'])

  const existingMembers = [
    viewMember('normal-a'),
    viewMember('op2p-sub-alpha'),
    viewMember('normal-b'),
  ]
  const editPreset = new Set(existingMembers.map((member) => member.uid))
  expect(
    selectedBundleMembers(reordered, editPreset).map((member) => member.uid),
  ).toEqual(['normal-b', 'op2p-sub-alpha', 'normal-a'])
})

it('reports drag-reordered cards as moved in the overwrite diff', () => {
  const current = [viewMember('normal-a'), viewMember('normal-b')]
  const reorderedItems = [profile('normal-b'), profile('normal-a')]
  const rows = diffMembers(
    selectedBundleMembers(reorderedItems, new Set(['normal-a', 'normal-b'])),
    current,
  )
  expect(rows.map(({ member, status }) => [member.uid, status])).toEqual([
    ['normal-b', 'moved'],
    ['normal-a', 'moved'],
  ])
})

it('ignores unresolved selected uids while missing current members stay removed', () => {
  const current = [viewMember('normal-a'), viewMember('missing-member')]
  const draft = selectedBundleMembers(
    items,
    new Set(['normal-a', 'missing-member', 'normal-b']),
  )
  expect(draft.map((member) => member.uid)).toEqual(['normal-a', 'normal-b'])
  expect(
    diffMembers(draft, current).map(({ member, status }) => [
      member.uid,
      status,
    ]),
  ).toEqual([
    ['normal-a', 'unchanged'],
    ['normal-b', 'added'],
    ['missing-member', 'removed'],
  ])
})

it('keeps duplicate conflict rows distinct by reason and index', () => {
  const base = {
    code: 'referenceDropped',
    field: 'dns.nameserver-policy',
    name: 'missing-provider',
    source: 'Member A',
  }
  const first = conflictRowKey(
    { ...base, reason: 'rule-set a' } as ConflictEntry,
    0,
  )
  const second = conflictRowKey(
    { ...base, reason: 'rule-set b' } as ConflictEntry,
    1,
  )
  const identicalAtZero = conflictRowKey(
    { ...base, reason: 'same reason' } as ConflictEntry,
    0,
  )
  const identicalAtOne = conflictRowKey(
    { ...base, reason: 'same reason' } as ConflictEntry,
    1,
  )
  expect(first).not.toBe(second)
  expect(identicalAtZero).not.toBe(identicalAtOne)
})

it('compares overwrite diffs in the same priority order', () => {
  const current = [
    viewMember('normal-a'),
    viewMember('normal-b'),
    viewMember('normal-c'),
  ]
  expect(
    diffMembers(
      [
        { uid: 'normal-a', name: 'normal-a' },
        { uid: 'normal-b', name: 'normal-b' },
      ],
      current,
    ).map(({ member, status }) => [member.uid, status]),
  ).toEqual([
    ['normal-a', 'unchanged'],
    ['normal-b', 'unchanged'],
    ['normal-c', 'removed'],
  ])
  expect(
    diffMembers(
      [
        { uid: 'normal-b', name: 'normal-b' },
        { uid: 'normal-a', name: 'normal-a' },
        { uid: 'normal-d', name: 'normal-d' },
      ],
      current,
    ).map(({ member, status }) => [member.uid, status]),
  ).toEqual([
    ['normal-b', 'moved'],
    ['normal-a', 'moved'],
    ['normal-d', 'added'],
    ['normal-c', 'removed'],
  ])
})

it('numbers detail rows in view priority order without primary roles', () => {
  const viewMembers = [
    viewMember('normal-b', 'B'),
    viewMember('normal-a', 'A'),
    viewMember('normal-c', 'C'),
  ]
  expect(numberedMembers(viewMembers)).toEqual([
    { member: viewMembers[0], position: 1 },
    { member: viewMembers[1], position: 2 },
    { member: viewMembers[2], position: 3 },
  ])
})

it('renders every conflict message from locale resources', async () => {
  const en = bundleLocales.en
  const instance = i18next.createInstance()
  await instance.init({
    lng: 'en',
    fallbackLng: false,
    ns: ['translation'],
    defaultNS: 'translation',
    resources: { en: { translation: { bundle: en } } },
    interpolation: { escapeValue: false },
  })
  const t = instance.t.bind(instance) as unknown as Parameters<
    typeof conflictMessage
  >[0]
  const codes = [
    'malformedField',
    'topLevelConflict',
    'groupIncompatible',
    'nameRenamed',
    'referenceDropped',
    'ruleShadowed',
  ]
  for (const code of codes) {
    const rendered = conflictMessage(t, {
      code,
      field: 'rules',
      name: 'old → new',
      source: 'Member A',
      reason: 'diagnostic detail',
    } as unknown as ConflictEntry)
    expect(rendered.length).toBeGreaterThan(0)
    expect(rendered).not.toContain('{{')
    expect(rendered).not.toBe(en.page.conflict.unknown)
  }
})

it('keeps all locale conflict keys aligned and removes primary copy', () => {
  const expectedConflictKeys = [
    'groupIncompatible',
    'malformedField',
    'nameRenamed',
    'referenceDropped',
    'ruleShadowed',
    'topLevelConflict',
    'unknown',
  ]
  const entries = Object.entries(bundleLocales)
  expect(entries.length).toBeGreaterThanOrEqual(14)
  for (const [locale, json] of entries) {
    expect(Object.keys(json.page.conflict).sort(), locale).toEqual(
      expectedConflictKeys,
    )
    for (const key of expectedConflictKeys) {
      const message = json.page.conflict[key]
      expect(typeof message, `${locale}.${key}`).toBe('string')
      expect(message.length, `${locale}.${key}`).toBeGreaterThan(0)
    }
    expect(json.page.details.primary, locale).toBeUndefined()
    expect(json.components.primary, locale).toBeUndefined()
    expect(json.page.details.members.length, locale).toBeGreaterThan(0)
  }
})
