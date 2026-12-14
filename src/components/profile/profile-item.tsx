import { useSortable } from '@dnd-kit/react/sortable'
import {
  CheckBoxOutlineBlankRounded,
  CheckBoxRounded,
  DragIndicatorRounded,
  RefreshRounded,
} from '@mui/icons-material'
import {
  Box,
  CircularProgress,
  IconButton,
  keyframes,
  LinearProgress,
  Menu,
  MenuItem,
  Typography,
} from '@mui/material'
import { useLockFn } from 'ahooks'
import dayjs from 'dayjs'
import {
  memo,
  type ReactNode,
  useCallback,
  useEffect,
  useEffectEvent,
  useReducer,
  useRef,
  useState,
} from 'react'
import { useTranslation } from 'react-i18next'

import { getNextUpdateTime, updateProfile, viewProfile } from '@/services/cmds'
import { mutate } from '@/services/mutate'
import { showNotice } from '@/services/notice-service'
import { revalidateQuery } from '@/services/query-client'
import {
  useProfileLoadingCache,
  useSetProfileLoading,
} from '@/store/app-store-context'
import type { TranslationKey } from '@/types/generated/i18n-keys'
import { debugLog } from '@/utils/debug'
import { isValidUrl } from '@/utils/network'
import { openExternalUrl } from '@/utils/open-external-url'
import parseTraffic from '@/utils/parse-traffic'

import { isOpenP2pSubscriptionUid } from './openp2p-subscription'
import { ProfileBox } from './profile-box'
import {
  ProfileItemDialogs,
  type ProfileItemDialogState,
} from './profile-item-dialogs'
import { type ProfileMenuAction, profileMenuActions } from './profile-menu'
const round = keyframes`
  from { transform: rotate(0deg); }
  to { transform: rotate(360deg); }
`

export interface ProfileItemProps {
  id: string
  index: number
  selected: boolean
  activating: boolean
  itemData: IProfileItem
  mutateProfiles: () => Promise<void>
  onSelect: (uid: string, force: boolean) => void
  onEdit: (item: IProfileItem) => void
  onSave?: (uid: string, prev?: string, curr?: string) => void
  onDelete: (uid: string) => void
  batchMode?: boolean
  isSelected?: boolean
  onSelectionChange?: (uid: string) => void
  /** Display name override (e.g. a localized default name). */
  titleOverride?: string
  /** Extra elements after the title (e.g. a badge or inline action). */
  titleAdornment?: ReactNode
  /** Horizontal space in px reserved for `titleAdornment` in the fixed title row. */
  titleAdornmentReserve?: number
  /** Replaces the description/traffic rows for custom cards. */
  details?: ReactNode
  /** Replaces the default context menu. */
  menu?: ContextMenuItem[]
  /** Whether batch mode can select this card. Defaults to true. */
  selectable?: boolean
  timerUpdateRevision: number
  completedUpdateRevision: number
}

export type ContextMenuItem = {
  label: string
  handler: () => void
  disabled: boolean
  danger?: boolean
}

const EMPTY_CONTEXT_MENU: ContextMenuItem[] = []

const ProfileItemBase = (props: ProfileItemProps) => {
  const {
    id,
    index,
    selected,
    activating,
    itemData,
    mutateProfiles,
    onSelect,
    onEdit,
    onSave,
    onDelete,
    batchMode,
    isSelected,
    onSelectionChange,
    titleOverride,
    titleAdornment,
    titleAdornmentReserve = 0,
    details,
    menu,
    selectable = true,
    timerUpdateRevision,
    completedUpdateRevision,
  } = props

  const [element, setElement] = useState<Element | null>(null)
  const handleRef = useRef<HTMLButtonElement | null>(null)
  useSortable({
    id,
    index,
    element,
    handle: handleRef,
  })

  const { t } = useTranslation()
  const [anchorEl, setAnchorEl] = useState<HTMLElement | null>(null)
  const [position, setPosition] = useState({ left: 0, top: 0 })
  const loadingCache = useProfileLoadingCache()
  const setProfileLoading = useSetProfileLoading()

  const [showNextUpdate, setShowNextUpdate] = useState(false)
  const [nextUpdateTime, setNextUpdateTime] = useState('')
  const refreshTimeoutRef = useRef<ReturnType<typeof setTimeout> | undefined>(
    undefined,
  )
  const setLoading = useCallback(
    (loading: boolean) => {
      setProfileLoading([itemData.uid!], loading)
    },
    [itemData.uid, setProfileLoading],
  )

  const { uid, name = 'Profile', extra, updated = 0, option } = itemData
  const displayName = titleOverride ?? name
  const openP2pSubscription = isOpenP2pSubscriptionUid(uid)

  const fetchNextUpdateTimeCallback = useCallback(
    async (forceRefresh = false) => {
      if (
        itemData.option?.update_interval &&
        itemData.option.update_interval > 0
      ) {
        try {
          debugLog(`尝试获取配置 ${itemData.uid} 的下次更新时间`)

          if (forceRefresh) {
            debugLog(`强制刷新定时器任务`)
          }

          const nextUpdate = await getNextUpdateTime(itemData.uid!)
          debugLog(`获取到下次更新时间结果:`, nextUpdate)

          if (nextUpdate) {
            const nextUpdateDate = dayjs(nextUpdate * 1000)
            const now = dayjs()

            if (nextUpdateDate.isBefore(now)) {
              setNextUpdateTime(
                t('profiles.components.profileItem.status.lastUpdateFailed'),
              )
            } else {
              const diffMinutes = nextUpdateDate.diff(now, 'minute')

              if (diffMinutes < 60) {
                if (diffMinutes <= 0) {
                  setNextUpdateTime(
                    `${t('profiles.components.profileItem.status.nextUp')} <1m`,
                  )
                } else {
                  setNextUpdateTime(
                    `${t('profiles.components.profileItem.status.nextUp')} ${diffMinutes}m`,
                  )
                }
              } else {
                const hours = Math.floor(diffMinutes / 60)
                const mins = diffMinutes % 60
                setNextUpdateTime(
                  `${t('profiles.components.profileItem.status.nextUp')} ${hours}h ${mins}m`,
                )
              }
            }
          } else {
            debugLog(`返回的下次更新时间为空`)
            setNextUpdateTime(
              t('profiles.components.profileItem.status.noSchedule'),
            )
          }
        } catch (err) {
          console.error(`获取下次更新时间出错:`, err)
          setNextUpdateTime(t('profiles.components.profileItem.status.unknown'))
        }
      } else {
        debugLog(`该配置未设置更新间隔或间隔为0`)
        setNextUpdateTime(
          t('profiles.components.profileItem.status.autoUpdateDisabled'),
        )
      }
    },
    [itemData.option?.update_interval, itemData.uid, t],
  )
  const fetchNextUpdateTime = useLockFn(fetchNextUpdateTimeCallback)

  const toggleUpdateTimeDisplay = (e: React.MouseEvent) => {
    e.stopPropagation()

    if (!showNextUpdate) {
      fetchNextUpdateTime()
    }

    setShowNextUpdate(!showNextUpdate)
  }

  useEffect(() => {
    if (showNextUpdate) {
      fetchNextUpdateTime()
    }
  }, [
    fetchNextUpdateTime,
    showNextUpdate,
    itemData.option?.update_interval,
    updated,
  ])

  const isNextUpdateShown = useEffectEvent(() => showNextUpdate)

  useEffect(() => {
    if (timerUpdateRevision === 0 || !isNextUpdateShown()) return

    if (refreshTimeoutRef.current !== undefined) {
      clearTimeout(refreshTimeoutRef.current)
    }
    refreshTimeoutRef.current = window.setTimeout(() => {
      fetchNextUpdateTime(true)
    }, 1000)

    return () => {
      if (refreshTimeoutRef.current !== undefined) {
        clearTimeout(refreshTimeoutRef.current)
      }
    }
  }, [fetchNextUpdateTime, timerUpdateRevision])

  useEffect(() => {
    if (completedUpdateRevision === 0 || !isNextUpdateShown()) return
    fetchNextUpdateTime()
  }, [completedUpdateRevision, fetchNextUpdateTime])

  const hasUrl = !!itemData.url
  const hasExtra = !!extra // only subscription url has extra info
  const canUpdateProfile = hasUrl || openP2pSubscription

  const { upload = 0, download = 0, total = 0 } = extra ?? {}
  const from = parseUrl(itemData.url!)
  const description = itemData.desc
  const expire = parseExpire(extra?.expire)
  const progress = Math.min(
    Math.round(((download + upload) * 100) / (total + 0.01)) + 1,
    100,
  )

  const loading = loadingCache.has(itemData.uid!)

  const [, forceRefresh] = useReducer((value: number) => value + 1, 0)
  useEffect(() => {
    if (!hasUrl) return

    let timer: ReturnType<typeof setTimeout> | undefined

    const handler = () => {
      const now = Date.now()
      const lastUpdate = updated! * 1000
      if (now - lastUpdate >= 24 * 36e5) return

      const wait = now - lastUpdate >= 36e5 ? 30e5 : 5e4

      timer = setTimeout(() => {
        forceRefresh()
        handler()
      }, wait)
    }

    handler()

    return () => {
      if (timer) {
        clearTimeout(timer)
        timer = undefined
      }
    }
  }, [forceRefresh, hasUrl, updated])

  const [fileOpen, setFileOpen] = useState(false)
  const [rulesOpen, setRulesOpen] = useState(false)
  const [proxiesOpen, setProxiesOpen] = useState(false)
  const [groupsOpen, setGroupsOpen] = useState(false)
  const [mergeOpen, setMergeOpen] = useState(false)
  const [scriptOpen, setScriptOpen] = useState(false)
  const [confirmOpen, setConfirmOpen] = useState(false)
  const [qrOpen, setQrOpen] = useState(false)

  const dialogs: ProfileItemDialogState = {
    file: { open: fileOpen, onClose: () => setFileOpen(false) },
    rules: { open: rulesOpen, onClose: () => setRulesOpen(false) },
    proxies: { open: proxiesOpen, onClose: () => setProxiesOpen(false) },
    groups: { open: groupsOpen, onClose: () => setGroupsOpen(false) },
    merge: { open: mergeOpen, onClose: () => setMergeOpen(false) },
    script: { open: scriptOpen, onClose: () => setScriptOpen(false) },
    confirm: { open: confirmOpen, onClose: () => setConfirmOpen(false) },
    qr: { open: qrOpen, onClose: () => setQrOpen(false) },
  }

  const onOpenHome = () => {
    setAnchorEl(null)
    if (!itemData.home) return
    void openExternalUrl(itemData.home).catch(showNotice.error)
  }

  const onEditInfo = () => {
    setAnchorEl(null)
    onEdit(itemData)
  }

  const onShareQrCode = () => {
    setAnchorEl(null)
    setQrOpen(true)
  }

  const onEditFile = () => {
    setAnchorEl(null)
    setFileOpen(true)
  }

  const onEditRules = () => {
    setAnchorEl(null)
    setRulesOpen(true)
  }

  const onEditProxies = () => {
    setAnchorEl(null)
    setProxiesOpen(true)
  }

  const onEditGroups = () => {
    setAnchorEl(null)
    setGroupsOpen(true)
  }

  const onEditMerge = () => {
    setAnchorEl(null)
    setMergeOpen(true)
  }

  const onEditScript = () => {
    setAnchorEl(null)
    setScriptOpen(true)
  }

  const onForceSelect = () => {
    setAnchorEl(null)
    onSelect(id, true)
  }

  const onOpenFile = useLockFn(async () => {
    setAnchorEl(null)
    try {
      await mutate(() => viewProfile(itemData.uid!), {
        id: 'view-profile',
        errorNotice: false,
      })
    } catch (err) {
      showNotice.error(err)
    }
  })

  /// 0 不使用任何代理
  /// 1 使用订阅好的代理
  /// 2 至少使用一个代理，根据订阅，如果没订阅，默认使用系统代理
  const onUpdate = useLockFn(async (type: 0 | 1 | 2): Promise<void> => {
    setAnchorEl(null)
    setLoading(true)

    const option: Partial<IProfileOption> = {}
    if (!openP2pSubscription && type === 0) {
      option.with_proxy = false
      option.self_proxy = false
    } else if (!openP2pSubscription && type === 2) {
      if (itemData.option?.self_proxy) {
        option.with_proxy = false
        option.self_proxy = true
      } else {
        option.with_proxy = true
        option.self_proxy = false
      }
    }

    try {
      const payload = Object.keys(option).length > 0 ? option : undefined
      const result = await mutate(() => updateProfile(itemData.uid!, payload), {
        id: `update-profile:${itemData.uid}`,
        errorNotice: false,
      })

      if (openP2pSubscription && result.ok) {
        void revalidateQuery(['getOpenP2pState']).catch(() => {})
      }
      void mutateProfiles()
    } catch (error) {
      if (openP2pSubscription) showNotice.error(error)
    } finally {
      setLoading(false)
    }
  })

  const menuLabels: Record<ProfileMenuAction, TranslationKey> = {
    home: 'profiles.components.menu.home',
    select: 'profiles.components.menu.select',
    shareQrCode: 'profiles.components.menu.shareQrCode',
    editInfo: 'profiles.components.menu.editInfo',
    editFile: 'profiles.components.menu.editFile',
    editRules: 'profiles.components.menu.editRules',
    editProxies: 'profiles.components.menu.editProxies',
    editGroups: 'profiles.components.menu.editGroups',
    extendConfig: 'profiles.components.menu.extendConfig',
    extendScript: 'profiles.components.menu.extendScript',
    openFile: 'profiles.components.menu.openFile',
    update: 'profiles.components.menu.update',
    updateViaProxy: 'profiles.components.menu.updateViaProxy',
    delete: 'shared.actions.delete',
  }

  const menuHandlers: Record<ProfileMenuAction, () => void> = {
    home: onOpenHome,
    select: onForceSelect,
    shareQrCode: onShareQrCode,
    editInfo: onEditInfo,
    editFile: onEditFile,
    editRules: onEditRules,
    editProxies: onEditProxies,
    editGroups: onEditGroups,
    extendConfig: onEditMerge,
    extendScript: onEditScript,
    openFile: onOpenFile,
    // OpenP2P updates use the stored fetch settings; the card offers no one-off override.
    update: () => onUpdate(openP2pSubscription ? 1 : 0),
    updateViaProxy: () => onUpdate(2),
    delete: () => {
      setAnchorEl(null)
      if (batchMode) {
        if (onSelectionChange) {
          onSelectionChange(id)
        }
      } else {
        setConfirmOpen(true)
      }
    },
  }

  const menuDisabled: Partial<Record<ProfileMenuAction, boolean>> = {
    editRules: !option?.rules,
    editProxies: !option?.proxies,
    editGroups: !option?.groups,
    extendConfig: !option?.merge,
    extendScript: !option?.script,
  }

  // The context menu is closed on almost every render; building its items
  // only while open keeps the idle path allocation-free.
  const contextMenu: ContextMenuItem[] =
    anchorEl === null
      ? EMPTY_CONTEXT_MENU
      : profileMenuActions(itemData, openP2pSubscription).map((action) => ({
          label: menuLabels[action],
          handler: menuHandlers[action],
          disabled: menuDisabled[action] ?? false,
          ...(action === 'delete' ? { danger: true } : {}),
        }))
  const boxStyle = {
    height: 26,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
  }

  return (
    <Box ref={setElement} sx={{ position: 'relative', borderRadius: '8px' }}>
      <ProfileBox
        aria-selected={selected}
        onClick={(e) => {
          if (activating) {
            e.preventDefault()
            e.stopPropagation()
            return
          }
          onSelect(id, false)
        }}
        onContextMenu={(event) => {
          const { clientX, clientY } = event
          setPosition({ top: clientY, left: clientX })
          setAnchorEl(event.currentTarget as HTMLElement)
          event.preventDefault()
        }}
      >
        {activating && (
          <Box
            sx={{
              position: 'absolute',
              display: 'flex',
              justifyContent: 'center',
              alignItems: 'center',
              inset: 0,
              borderRadius: 'inherit',
              zIndex: 10,
              backdropFilter: 'blur(2px)',
              backgroundColor: 'rgba(0, 0, 0, 0.1)',
            }}
          >
            <CircularProgress
              color="inherit"
              size={20}
              sx={{
                animation: 'pulse 1.5s ease-in-out infinite',
              }}
            />
          </Box>
        )}
        <Box sx={{ position: 'relative' }}>
          <Box sx={{ display: 'flex', justifyContent: 'start' }}>
            {batchMode && selectable && (
              <IconButton
                size="small"
                sx={{ padding: '2px', marginRight: '4px', marginLeft: '-8px' }}
                onClick={(e) => {
                  e.stopPropagation()
                  if (onSelectionChange) {
                    onSelectionChange(id)
                  }
                }}
              >
                {isSelected ? (
                  <CheckBoxRounded color="primary" />
                ) : (
                  <CheckBoxOutlineBlankRounded />
                )}
              </IconButton>
            )}
            <Box
              ref={handleRef}
              sx={{
                display: 'flex',
                margin: 'auto 0',
                ...(batchMode && { marginLeft: '-4px' }),
              }}
            >
              <DragIndicatorRounded
                sx={[
                  { cursor: 'move', marginLeft: '-6px' },
                  ({ palette: { text } }) => {
                    return { color: text.primary }
                  },
                ]}
              />
            </Box>

            <Typography
              sx={{
                width: `calc(100% - ${
                  (batchMode && selectable ? 56 : 36) + titleAdornmentReserve
                }px)`,
                fontSize: '18px',
                fontWeight: '600',
                lineHeight: '26px',
              }}
              variant="h6"
              component="h2"
              noWrap
              title={displayName!}
            >
              {displayName}
            </Typography>
            {titleAdornment}
          </Box>

          {canUpdateProfile && (
            <IconButton
              title={t('shared.actions.refresh')}
              sx={{
                position: 'absolute',
                p: '3px',
                top: -1,
                right: -5,
                animation: loading ? `1s linear infinite ${round}` : 'none',
              }}
              size="small"
              color="inherit"
              disabled={loading}
              onClick={(e) => {
                e.stopPropagation()
                if (activating || loading) {
                  return
                }
                onUpdate(1)
              }}
            >
              <RefreshRounded color="inherit" />
            </IconButton>
          )}
        </Box>
        {details ?? (
          <>
            <Box sx={boxStyle}>
              {description ? (
                <Typography
                  noWrap
                  title={description}
                  sx={{ fontSize: '14px' }}
                >
                  {description}
                </Typography>
              ) : (
                hasUrl && (
                  <Typography
                    noWrap
                    title={`${t('shared.labels.from')} ${from}`}
                  >
                    {from}
                  </Typography>
                )
              )}
              {canUpdateProfile && (
                <Box
                  sx={{
                    display: 'flex',
                    justifyContent: 'flex-end',
                    ml: 'auto',
                  }}
                >
                  <Typography
                    noWrap
                    component="span"
                    title={
                      showNextUpdate
                        ? t('profiles.components.profileItem.tooltips.showLast')
                        : `${t('shared.labels.updateTime')}: ${parseExpire(updated!)}\n${t('profiles.components.profileItem.tooltips.showNext')}`
                    }
                    sx={{
                      fontSize: 14,
                      textAlign: 'right',
                      cursor: 'pointer',
                      display: 'inline-block',
                      borderBottom: '1px dashed transparent',
                      transition: 'all 0.2s',
                      '&:hover': {
                        borderBottomColor: 'primary.main',
                        color: 'primary.main',
                      },
                    }}
                    onClick={toggleUpdateTimeDisplay}
                  >
                    {showNextUpdate
                      ? nextUpdateTime
                      : updated! > 0
                        ? dayjs(updated! * 1000).fromNow()
                        : ''}
                  </Typography>
                </Box>
              )}
            </Box>
            {hasExtra ? (
              <Box sx={{ ...boxStyle, fontSize: 14 }}>
                <span title={t('shared.labels.usedTotal')}>
                  {parseTraffic(upload + download)} / {parseTraffic(total)}
                </span>
                <span title={t('shared.labels.expireTime')}>{expire}</span>
              </Box>
            ) : (
              <Box
                sx={{ ...boxStyle, fontSize: 12, justifyContent: 'flex-end' }}
              >
                <span title={t('shared.labels.updateTime')}>
                  {parseExpire(updated!)}
                </span>
              </Box>
            )}
          </>
        )}
        <LinearProgress
          variant="determinate"
          value={progress}
          style={{ opacity: total > 0 ? 1 : 0 }}
        />
      </ProfileBox>

      <Menu
        open={!!anchorEl}
        anchorEl={anchorEl}
        onClose={() => setAnchorEl(null)}
        anchorPosition={position}
        anchorReference="anchorPosition"
        transitionDuration={225}
        slotProps={{ list: { sx: { py: 0.5 } } }}
        onContextMenu={(e) => {
          setAnchorEl(null)
          e.preventDefault()
        }}
      >
        {(menu ?? contextMenu).map((item) => (
          <MenuItem
            key={item.label}
            aria-label={t(item.label)}
            onClick={() => {
              setAnchorEl(null)
              item.handler()
            }}
            disabled={item.disabled}
            sx={[
              {
                minWidth: 120,
              },
              (theme) => {
                return {
                  color: item.danger ? theme.palette.error.main : undefined,
                }
              },
            ]}
            dense
          >
            {t(item.label)}
          </MenuItem>
        ))}
      </Menu>
      <ProfileItemDialogs
        uid={uid!}
        name={name!}
        itemData={itemData}
        option={option}
        openP2pSubscription={openP2pSubscription}
        onSave={(prev, curr) => onSave?.(id, prev, curr)}
        onDelete={() => onDelete(id)}
        mutateProfiles={mutateProfiles}
        dialogs={dialogs}
      />
    </Box>
  )
}

export const ProfileItem = memo(ProfileItemBase)

function parseUrl(url?: string) {
  if (!url) return ''
  return isValidUrl(url) ? new URL(url).host : 'local file'
}

function parseExpire(expire?: number) {
  if (!expire) return '-'
  return dayjs(expire * 1000).format('YYYY-MM-DD')
}
