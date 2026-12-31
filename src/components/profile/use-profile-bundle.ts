import { useLockFn } from 'ahooks'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type { useTranslation } from 'react-i18next'

import type { BundleMemberView, ConflictEntry } from '@/services/bindings'
import {
  deleteBundle,
  getBundleConflicts,
  getBundleView,
  refreshBundle,
  setBundleMembers,
} from '@/services/cmds'
import { mutate } from '@/services/mutate'
import { showNotice } from '@/services/notice-service'
import { revalidateQuery, useQuery } from '@/services/query-client'
import { debugLog } from '@/utils/debug'

import { isBundleUid } from './bundle-constants'
import {
  BUNDLE_CONFLICTS_QUERY_KEY,
  BUNDLE_VIEW_QUERY_KEY,
  refreshBundleQueries,
  shouldRetryBundleRefresh,
} from './bundle-queries'
import { isOpenP2pSubscriptionUid } from './openp2p-subscription'

// Auto member updates materialize the bundle after a debounce plus finalize;
// revalidate past that, then retry only if the result is still stale.
const TIMER_REFRESH_DELAY = 2500
const TIMER_REFRESH_RETRY_DELAY = 3500

export interface BundleConfirmState {
  mode: 'create' | 'overwrite'
}

export interface BundleDraftMember {
  uid: string
  name: string
}

export function conflictMessage(
  t: ReturnType<typeof useTranslation>['t'],
  conflict: ConflictEntry,
) {
  const params = {
    field: conflict.field,
    name: conflict.name,
    source: conflict.source,
  }
  return t(`bundle.page.conflict.${conflict.code}`, {
    ...params,
    defaultValue: t('bundle.page.conflict.unknown', params),
  })
}

export const numberedMembers = <T extends { uid: string; name: string }>(
  members: readonly T[],
) => members.map((member, index) => ({ member, position: index + 1 }))

type MemberDiff = 'added' | 'moved' | 'removed' | 'unchanged'

export function diffMembers(
  members: BundleDraftMember[],
  currentMembers: BundleMemberView[],
) {
  const currentIndex = new Map(
    currentMembers.map((member, index) => [member.uid, index]),
  )
  const nextUids = new Set(members.map((member) => member.uid))
  const rows: { member: BundleDraftMember; status: MemberDiff }[] = members.map(
    (member, index) => {
      const previous = currentIndex.get(member.uid)
      if (previous === undefined) return { member, status: 'added' }
      return {
        member,
        status: previous === index ? 'unchanged' : 'moved',
      }
    },
  )
  const removed = currentMembers
    .filter((member) => !nextUids.has(member.uid))
    .map((member) => ({ member, status: 'removed' as const }))
  return [...rows, ...removed]
}

/** Conflict rows can repeat code/field/name/source; index keeps React keys unique. */
export const conflictRowKey = (conflict: ConflictEntry, index: number) =>
  `${conflict.code}-${conflict.field}-${conflict.name}-${conflict.source}-${conflict.reason}-${index}`

/** Bundle members are normal profiles; the generated bundle itself is not. */
export const selectableBundleProfiles = (profileItems: IProfileItem[]) =>
  profileItems.filter((item) => item.uid && !isBundleUid(item.uid))

const isSubscriptionItem = (item: IProfileItem) =>
  isOpenP2pSubscriptionUid(item.uid)

/**
 * Selects every ordinary profile plus at most one OpenP2P subscription,
 * keeping the already selected subscription when there is one.
 */
export const selectAllBundleProfiles = (
  profileItems: IProfileItem[],
  selectedProfiles: ReadonlySet<string>,
): string[] => {
  const selectable = selectableBundleProfiles(profileItems)
  const subscriptions = selectable.filter(isSubscriptionItem)
  const keptSubscription =
    subscriptions.find((item) => selectedProfiles.has(item.uid!)) ??
    subscriptions[0]
  return selectable
    .filter((item) => !isSubscriptionItem(item) || item === keptSubscription)
    .map((item) => item.uid!)
}

export type BundleSelectionState = 'none' | 'partial' | 'all'

/** Completeness is cap-aware: one subscription is the full subscription set. */
export const bundleSelectionState = (
  selectableProfiles: readonly IProfileItem[],
  selectedProfiles: ReadonlySet<string>,
): BundleSelectionState => {
  const selected = selectableProfiles.filter(
    (item) => item.uid && selectedProfiles.has(item.uid),
  )
  if (selected.length === 0) return 'none'
  const ordinary = selectableProfiles.filter(
    (item) => item.uid && !isSubscriptionItem(item),
  )
  const subscriptions = selectableProfiles.filter(
    (item) => item.uid && isSubscriptionItem(item),
  )
  const selectedSubscriptions = selected.filter(isSubscriptionItem)
  const complete =
    selected.length - selectedSubscriptions.length === ordinary.length &&
    selectedSubscriptions.length === Math.min(subscriptions.length, 1)
  return complete ? 'all' : 'partial'
}

export const toggleBundleProfileSelection = (
  selectedProfiles: ReadonlySet<string>,
  uid: string,
): { selected: Set<string>; refused: boolean } => {
  const selected = new Set(selectedProfiles)
  if (selected.has(uid)) {
    selected.delete(uid)
    return { selected, refused: false }
  }
  const hasOtherSubscription = [...selected].some((candidate) =>
    isOpenP2pSubscriptionUid(candidate),
  )
  if (isOpenP2pSubscriptionUid(uid) && hasOtherSubscription) {
    return { selected, refused: true }
  }
  selected.add(uid)
  return { selected, refused: false }
}

/** The bundle draft may carry one subscription even if a stale selection has more. */
export const selectedBundleMembers = (
  profileItems: IProfileItem[],
  selectedProfiles: ReadonlySet<string>,
): BundleDraftMember[] => {
  const selected = profileItems.filter(
    (item) =>
      item.uid && !isBundleUid(item.uid) && selectedProfiles.has(item.uid),
  )
  const subscription = selected.find(isSubscriptionItem)
  return selected
    .filter((item) => !isSubscriptionItem(item) || item === subscription)
    .map((item) => ({ uid: item.uid!, name: item.name || item.uid! }))
}

interface Options {
  profileItems: IProfileItem[]
  completedUpdateRevisions: ReadonlyMap<string, number>
  onLogsChanged: () => void
  /** Page switches to batch mode for member editing. */
  onEditMembers: () => void
  /** Page leaves the bundle selection intent after create/update. */
  onSelectionCleared: () => void
}

/**
 * FORK: owns the Profile Bundle page state: backend view/conflicts, freshness
 * revalidation, selection intent, create/update/delete/refresh actions and the
 * dialogs' open state. Keeps the upstream page wiring small.
 */
export function useProfileBundle({
  profileItems,
  completedUpdateRevisions,
  onLogsChanged,
  onEditMembers,
  onSelectionCleared,
}: Options) {
  const [editMode, setEditMode] = useState(false)
  const [detailsOpen, setDetailsOpen] = useState(false)
  const [deleteOpen, setDeleteOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [confirm, setConfirm] = useState<BundleConfirmState | null>(null)
  const [selectedProfiles, setSelectedProfiles] = useState<Set<string>>(
    () => new Set(),
  )
  const selectedProfilesRef = useRef(selectedProfiles)
  const updateSelection = useCallback((next: Set<string>) => {
    selectedProfilesRef.current = next
    setSelectedProfiles(next)
  }, [])

  const viewQuery = useQuery({
    queryKey: BUNDLE_VIEW_QUERY_KEY,
    queryFn: getBundleView,
  })
  const view = viewQuery.data ?? null
  const conflictsQuery = useQuery({
    queryKey: BUNDLE_CONFLICTS_QUERY_KEY,
    queryFn: getBundleConflicts,
    enabled: Boolean(view),
  })
  const conflicts: ConflictEntry[] = conflictsQuery.data ?? []

  const viewRef = useRef(view)
  viewRef.current = view
  const memberUids = useMemo(
    () => view?.members.map((member) => member.uid).join('|') ?? '',
    [view],
  )

  const refetchViewRef = useRef(viewQuery.refetch)
  refetchViewRef.current = viewQuery.refetch

  const notifiedErrorRef = useRef<unknown>(null)
  const viewError = viewQuery.error
  useEffect(() => {
    if (viewError && notifiedErrorRef.current !== viewError) {
      notifiedErrorRef.current = viewError
      showNotice.error(viewError)
    }
  }, [viewError])

  // Member updates regenerate the bundle shortly after completion; revalidate
  // past the materializer, then retry once only if the bundle is still stale.
  const memberRevisionsRef = useRef<Map<string, number>>(new Map())
  useEffect(() => {
    const currentView = viewRef.current
    if (!currentView) return
    const previous = memberRevisionsRef.current
    const next = new Map<string, number>()
    let memberUpdated = false
    for (const member of currentView.members) {
      const revision = completedUpdateRevisions.get(member.uid) ?? 0
      next.set(member.uid, revision)
      if (previous.has(member.uid) && previous.get(member.uid) !== revision) {
        memberUpdated = true
      }
    }
    memberRevisionsRef.current = next
    if (!memberUpdated) return
    let cancelled = false
    let retry: ReturnType<typeof setTimeout> | undefined
    const first = setTimeout(() => {
      void (async () => {
        try {
          const result = await refetchViewRef.current()
          await revalidateQuery(BUNDLE_CONFLICTS_QUERY_KEY)
          if (!shouldRetryBundleRefresh(cancelled, result.data?.stale)) return
          retry = setTimeout(() => {
            void refreshBundleQueries().catch((retryError) => {
              debugLog(
                '[ProfileBundle] slow-finalize revalidation failed',
                retryError,
              )
            })
          }, TIMER_REFRESH_RETRY_DELAY)
        } catch (error) {
          // Background freshness check; never leave an unhandled rejection.
          debugLog(
            '[ProfileBundle] bundle freshness revalidation failed',
            error,
          )
        }
      })()
    }, TIMER_REFRESH_DELAY)
    return () => {
      cancelled = true
      clearTimeout(first)
      if (retry) clearTimeout(retry)
    }
  }, [memberUids, completedUpdateRevisions])

  const bundleExists = useMemo(
    () => profileItems.some((item) => isBundleUid(item.uid)),
    [profileItems],
  )
  // The generated bundle is not a normal batch target: it has its own confirmed
  // delete flow and can never be a bundle member.
  const selectableProfiles = useMemo(
    () => selectableBundleProfiles(profileItems),
    [profileItems],
  )
  const selectedMembers = useMemo<BundleDraftMember[]>(
    () => selectedBundleMembers(profileItems, selectedProfiles),
    [profileItems, selectedProfiles],
  )
  const isBundleItem = useCallback(
    (uid?: string | null) => isBundleUid(uid),
    [],
  )

  const requestBundleAction = () => {
    if (selectedMembers.length < 2) return
    setConfirm({
      mode: bundleExists ? 'overwrite' : 'create',
    })
  }

  const toggleSelection = useCallback(
    (uid: string) => {
      const result = toggleBundleProfileSelection(
        selectedProfilesRef.current,
        uid,
      )
      if (result.refused) {
        showNotice.error(
          'openp2p.upstream.profiles.page.feedback.errors.openp2pBundleLimit',
        )
        return
      }
      updateSelection(result.selected)
    },
    [updateSelection],
  )

  const selectAll = () => {
    updateSelection(
      new Set(
        selectAllBundleProfiles(profileItems, selectedProfilesRef.current),
      ),
    )
  }

  const clearSelection = () => {
    updateSelection(new Set())
  }

  const confirmBundleAction = useLockFn(async () => {
    if (!confirm || selectedMembers.length < 2) return
    setBusy(true)
    try {
      await mutate(
        () => setBundleMembers(selectedMembers.map((member) => member.uid)),
        {
          id: 'set-bundle-members',
          errorNotice: false,
          revalidate: [
            ['getProfiles'],
            BUNDLE_VIEW_QUERY_KEY,
            BUNDLE_CONFLICTS_QUERY_KEY,
          ],
        },
      )
      setConfirm(null)
      setEditMode(false)
      updateSelection(new Set())
      onSelectionCleared()
      showNotice.success(
        confirm.mode === 'overwrite'
          ? 'bundle.page.notices.updated'
          : 'bundle.page.notices.created',
      )
      onLogsChanged()
    } catch (err: any) {
      showNotice.error(err)
    } finally {
      setBusy(false)
    }
  })

  const editMembers = () => {
    setDetailsOpen(false)
    setEditMode(true)
    const uids = (viewRef.current?.members ?? []).map((member) => member.uid)
    const subscription = uids.find((uid) => isOpenP2pSubscriptionUid(uid))
    updateSelection(
      new Set(
        uids.filter(
          (uid) => !isOpenP2pSubscriptionUid(uid) || uid === subscription,
        ),
      ),
    )
    onEditMembers()
  }

  const endEdit = useCallback(() => {
    setEditMode(false)
  }, [])

  const refreshBundleAction = useLockFn(async () => {
    setBusy(true)
    try {
      const result = await mutate(() => refreshBundle(), {
        id: 'refresh-bundle',
        errorNotice: false,
        revalidate: [
          ['getProfiles'],
          BUNDLE_VIEW_QUERY_KEY,
          BUNDLE_CONFLICTS_QUERY_KEY,
        ],
      })
      if (!result.ok) {
        showNotice.info('bundle.page.notices.refreshBusy')
        return
      }
      const failed = result.value.failed.length
      if (failed === 0) {
        showNotice.success('bundle.page.notices.refreshed')
      } else {
        showNotice.warning('bundle.page.notices.refreshPartial', {
          count: failed,
        })
      }
    } catch (err: any) {
      showNotice.error(err)
    } finally {
      setBusy(false)
    }
  })

  const refresh = () => void refreshBundleAction()

  const deleteBundleAction = useLockFn(async () => {
    setBusy(true)
    try {
      await mutate(() => deleteBundle(), {
        id: 'delete-bundle',
        errorNotice: false,
        revalidate: [
          ['getProfiles'],
          BUNDLE_VIEW_QUERY_KEY,
          BUNDLE_CONFLICTS_QUERY_KEY,
        ],
      })
      setDeleteOpen(false)
      setDetailsOpen(false)
      showNotice.success('bundle.page.notices.deleted')
      onLogsChanged()
    } catch (err: any) {
      showNotice.error(err)
    } finally {
      setBusy(false)
    }
  })

  const confirmDelete = () => void deleteBundleAction()

  return {
    view,
    conflicts,
    busy,
    editMode,
    detailsOpen,
    deleteOpen,
    confirm,
    bundleExists,
    selectableProfiles,
    selectedMembers,
    selectedProfiles,
    isBundleItem,
    requestBundleAction,
    toggleSelection,
    selectAll,
    clearSelection,
    confirmBundle: () => void confirmBundleAction(),
    cancelConfirm: () => setConfirm(null),
    editMembers,
    endEdit,
    refresh,
    openDetails: () => setDetailsOpen(true),
    closeDetails: () => setDetailsOpen(false),
    openDeleteConfirm: () => setDeleteOpen(true),
    closeDeleteConfirm: () => setDeleteOpen(false),
    confirmDelete,
  }
}
