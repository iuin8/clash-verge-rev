import i18next from 'i18next'
import { expect, it, vi } from 'vitest'

import type { BundleMemberView, ConflictEntry } from '@/services/bindings'

import {
  bundleSelectionState,
  conflictMessage,
  conflictRowKey,
  diffMembers,
  initialBundleMemberOrder,
  moveBundleMember,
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
    actions: { moveUp: string; moveDown: string }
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

it('select-all picks every ordinary profile and at most one subscription', () => {
  expect(selectAllBundleProfiles(items, [])).toEqual([
    'normal-a',
    'op2p-sub-alpha',
    'normal-b',
  ])
})

it('select-all keeps the selected subscription and existing priority order', () => {
  expect(selectAllBundleProfiles(items, ['normal-b', 'op2p-sub-beta'])).toEqual(
    ['normal-b', 'op2p-sub-beta', 'normal-a'],
  )
})

it('refuses a second subscription and keeps the ordered selection intact', () => {
  const first = toggleBundleProfileSelection(
    ['normal-a', 'op2p-sub-alpha'],
    'op2p-sub-beta',
  )
  expect(first.refused).toBe(true)
  expect(first.uids).toEqual(['normal-a', 'op2p-sub-alpha'])
})

it('lets the selected subscription be deselected and replaced', () => {
  const deselected = toggleBundleProfileSelection(
    ['op2p-sub-alpha'],
    'op2p-sub-alpha',
  )
  expect(deselected.refused).toBe(false)
  expect(deselected.uids).toEqual([])

  const replaced = toggleBundleProfileSelection(
    deselected.uids,
    'op2p-sub-beta',
  )
  expect(replaced.refused).toBe(false)
  expect(replaced.uids).toEqual(['op2p-sub-beta'])
})

it('toggling members never reorders existing members and appends new ones', () => {
  const initial = ['normal-b', 'normal-a']
  const added = toggleBundleProfileSelection(initial, 'op2p-sub-alpha')
  expect(added.uids).toEqual(['normal-b', 'normal-a', 'op2p-sub-alpha'])
  expect(initial).toEqual(['normal-b', 'normal-a'])

  const removed = toggleBundleProfileSelection(added.uids, 'normal-b')
  expect(removed.uids).toEqual(['normal-a', 'op2p-sub-alpha'])

  const readded = toggleBundleProfileSelection(removed.uids, 'normal-b')
  expect(readded.uids).toEqual(['normal-a', 'op2p-sub-alpha', 'normal-b'])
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

it('builds a draft in explicit priority order with at most one subscription', () => {
  const members = selectedBundleMembers(items, [
    'normal-b',
    'op2p-sub-beta',
    'op2p-sub-alpha',
    'normal-a',
    'bundle-main',
    'missing-profile',
  ])
  expect(members).toEqual([
    { uid: 'normal-b', name: 'normal-b' },
    { uid: 'op2p-sub-beta', name: 'op2p-sub-beta' },
    { uid: 'normal-a', name: 'normal-a' },
  ])
})

it('initializes edit mode from view.members priority order', () => {
  const viewMembers = [
    viewMember('normal-b', 'B'),
    viewMember('op2p-sub-alpha', 'Sub'),
    viewMember('normal-a', 'A'),
  ]
  const order = initialBundleMemberOrder(viewMembers)
  expect(order).toEqual(['normal-b', 'op2p-sub-alpha', 'normal-a'])
  expect(
    selectedBundleMembers(items, order).map((member) => member.uid),
  ).toEqual(['normal-b', 'op2p-sub-alpha', 'normal-a'])
})

it('moves members up and down for the confirm order and ignores boundary moves', () => {
  const order = ['normal-a', 'normal-b', 'op2p-sub-alpha']
  expect(moveBundleMember(order, order, 2, -1)).toEqual([
    'normal-a',
    'op2p-sub-alpha',
    'normal-b',
  ])
  expect(moveBundleMember(order, order, 0, 1)).toEqual([
    'normal-b',
    'normal-a',
    'op2p-sub-alpha',
  ])
  expect(moveBundleMember(order, order, 0, -1)).toBe(order)
  expect(moveBundleMember(order, order, 2, 1)).toBe(order)
})

it('keeps unresolved members in place while moving visible members', () => {
  const order = ['missing-top', 'normal-b', 'missing-middle', 'normal-a']
  const visibleUids = selectedBundleMembers(items, order).map(
    (member) => member.uid,
  )
  expect(visibleUids).toEqual(['normal-b', 'normal-a'])
  expect(moveBundleMember(order, visibleUids, 0, 1)).toEqual([
    'missing-top',
    'normal-a',
    'missing-middle',
    'normal-b',
  ])
  expect(moveBundleMember(order, visibleUids, 0, -1)).toBe(order)
})

it('submits the confirm dialog member order after reordering', () => {
  const ordered = initialBundleMemberOrder([
    viewMember('normal-a'),
    viewMember('normal-b'),
    viewMember('op2p-sub-alpha'),
  ])
  const moved = moveBundleMember(ordered, ordered, 2, -1)
  expect(
    selectedBundleMembers(items, moved).map((member) => member.uid),
  ).toEqual(['normal-a', 'op2p-sub-alpha', 'normal-b'])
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
    expect(json.page.actions.moveUp.length, locale).toBeGreaterThan(0)
    expect(json.page.actions.moveDown.length, locale).toBeGreaterThan(0)
  }
})
