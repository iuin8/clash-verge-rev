import { Box, List, ListItem, ListItemText, Typography } from '@mui/material'
import type { Ref } from 'react'
import { useImperativeHandle, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { BaseDialog, type DialogRef, Switch } from '@/components/base'
import { useSystemState } from '@/hooks/use-system-state'
import { useVerge } from '@/hooks/use-verge'
import {
  getEasytierOutbounds,
  setEasytierOverride,
  setEasytierTun,
} from '@/services/cmds'
import { mutate } from '@/services/mutate'
import { showNotice } from '@/services/notice-service'

type EasytierView = Awaited<ReturnType<typeof getEasytierOutbounds>>

/**
 * Advanced EasyTier host TUN switches.
 *
 * By default the switch follows the home page TUN mode: exit-side outbounds create a
 * host TUN while TUN mode is on, entry-side outbounds never do. The master switch
 * replaces that default with explicit per-outbound values for this profile.
 */
export function EasytierViewer({ ref }: { ref?: Ref<DialogRef> }) {
  const { t } = useTranslation()
  const { mutateVerge } = useVerge()
  const { isTunModeAvailable } = useSystemState()

  const [open, setOpen] = useState(false)
  const [view, setView] = useState<EasytierView | null>(null)
  const [loading, setLoading] = useState(false)
  const [updating, setUpdating] = useState<string | null>(null)

  const load = async () => {
    setLoading(true)
    try {
      setView(await getEasytierOutbounds())
    } catch (err: any) {
      showNotice.error(err)
    } finally {
      setLoading(false)
    }
  }

  useImperativeHandle(ref, () => ({
    open: () => {
      setOpen(true)
      void load()
    },
    close: () => setOpen(false),
  }))

  const afterWrite = async () => {
    await load()
    mutateVerge()
  }

  const toggleOverride = async (enabled: boolean) => {
    setUpdating('override')
    try {
      await mutate(() => setEasytierOverride(enabled), {
        id: 'set-easytier-override',
      })
      await afterWrite()
    } catch {
      // mutate already surfaced the failure; the switch keeps its previous value.
    } finally {
      setUpdating(null)
    }
  }

  const toggleOutbound = async (name: string, enabled: boolean) => {
    setUpdating(name)
    try {
      await mutate(() => setEasytierTun(name, enabled), {
        id: `set-easytier-tun-${name}`,
      })
      await afterWrite()
    } catch {
      // mutate already surfaced the failure; the switch keeps its previous value.
    } finally {
      setUpdating(null)
    }
  }

  const overrideEnabled = view?.override_enabled ?? false
  // Without TUN capability the master switch could only store an inert preference;
  // keep it operable when it is already on so a stale value can still be turned off.
  const masterSwitchDisabled =
    loading ||
    updating === 'override' ||
    (!isTunModeAvailable && !overrideEnabled)
  const outbounds = view?.outbounds ?? []
  const tunModeState = view?.tun_enabled
    ? t('shared.statuses.enabled')
    : t('shared.statuses.disabled')

  return (
    <BaseDialog
      open={open}
      title={t('openp2p.upstream.settings.modals.easytier.title')}
      okBtn={t('shared.actions.close')}
      disableCancel
      disableOk={loading}
      contentSx={{ width: { xs: 320, sm: 460 } }}
      onOk={() => setOpen(false)}
      onClose={() => setOpen(false)}
    >
      <Typography variant="body2" color="text.secondary">
        {t('openp2p.upstream.settings.modals.easytier.description')}
      </Typography>
      <Typography
        variant="caption"
        color="text.secondary"
        sx={{ display: 'block', mt: 1 }}
      >
        {t('settings.sections.system.toggles.tunMode')}: {tunModeState}
      </Typography>

      {!isTunModeAvailable && (
        <Typography variant="body2" color="warning.main" sx={{ mt: 1 }}>
          {t('openp2p.upstream.settings.modals.easytier.tunUnavailable')}
        </Typography>
      )}

      <ListItem disableGutters sx={{ mt: 1 }}>
        <ListItemText
          primary={t('openp2p.upstream.settings.modals.easytier.master')}
          secondary={t('openp2p.upstream.settings.modals.easytier.masterHint')}
        />
        <Switch
          edge="end"
          checked={overrideEnabled}
          disabled={masterSwitchDisabled}
          slotProps={{
            input: {
              'aria-label': t(
                'openp2p.upstream.settings.modals.easytier.master',
              ),
            },
          }}
          onChange={() => void toggleOverride(!overrideEnabled)}
        />
      </ListItem>

      {!loading && outbounds.length === 0 && (
        <Typography variant="body2" sx={{ mt: 2 }}>
          {t('openp2p.upstream.settings.modals.easytier.empty')}
        </Typography>
      )}

      <List dense disablePadding>
        {outbounds.map((outbound) => {
          const checked = overrideEnabled ? outbound.tun : outbound.default_tun
          return (
            <ListItem
              key={outbound.name}
              disableGutters
              sx={{ opacity: overrideEnabled ? 1 : 0.6 }}
            >
              <ListItemText
                primary={outbound.name}
                secondary={
                  overrideEnabled
                    ? t('openp2p.upstream.settings.modals.easytier.switchHint')
                    : t(
                        'openp2p.upstream.settings.modals.easytier.followsDefault',
                      )
                }
              />
              <Switch
                edge="end"
                checked={checked}
                disabled={
                  !overrideEnabled ||
                  !isTunModeAvailable ||
                  updating === outbound.name
                }
                slotProps={{
                  input: {
                    'aria-label': t(
                      'openp2p.upstream.settings.modals.easytier.switchLabel',
                      {
                        name: outbound.name,
                      },
                    ),
                  },
                }}
                onChange={() =>
                  void toggleOutbound(outbound.name, !outbound.tun)
                }
              />
            </ListItem>
          )
        })}
      </List>

      <Box sx={{ mt: 1 }}>
        <Typography variant="caption" color="text.secondary">
          {t('openp2p.upstream.settings.modals.easytier.scope')}
        </Typography>
      </Box>
    </BaseDialog>
  )
}
