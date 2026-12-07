import { Box, List, ListItem, ListItemText, Typography } from '@mui/material'
import type { Ref } from 'react'
import { useImperativeHandle, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { BaseDialog, type DialogRef, Switch } from '@/components/base'
import { useSystemState } from '@/hooks/use-system-state'
import { useVerge } from '@/hooks/use-verge'
import { getEasytierOutbounds, setEasytierTun } from '@/services/cmds'
import { mutate } from '@/services/mutate'
import { showNotice } from '@/services/notice-service'

type EasytierOutbound = Awaited<ReturnType<typeof getEasytierOutbounds>>[number]

/**
 * Per-profile host TUN switches for EasyTier outbounds.
 *
 * The subscription carries overlay topology only; whether an outbound creates a
 * host TUN device needs the Service/root and is therefore a local decision.
 */
export function EasytierViewer({ ref }: { ref?: Ref<DialogRef> }) {
  const { t } = useTranslation()
  const { verge, mutateVerge } = useVerge()
  const { isTunModeAvailable } = useSystemState()

  const [open, setOpen] = useState(false)
  const [outbounds, setOutbounds] = useState<EasytierOutbound[]>([])
  const [loading, setLoading] = useState(false)
  const [updating, setUpdating] = useState<string | null>(null)

  const load = async () => {
    setLoading(true)
    try {
      setOutbounds(await getEasytierOutbounds())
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

  const handleToggle = async (outbound: EasytierOutbound) => {
    const enabled = !outbound.tun
    setUpdating(outbound.name)
    try {
      await mutate(() => setEasytierTun(outbound.name, enabled), {
        id: `set-easytier-tun-${outbound.name}`,
      })
      setOutbounds((current) =>
        current.map((item) =>
          item.name === outbound.name ? { ...item, tun: enabled } : item,
        ),
      )
      mutateVerge()
    } catch {
      // mutate already surfaced the failure; the switch keeps its previous value.
    } finally {
      setUpdating(null)
    }
  }

  const globalContext = [
    `${t('settings.sections.system.toggles.tunMode')}: ${
      verge?.enable_tun_mode
        ? t('shared.statuses.enabled')
        : t('shared.statuses.disabled')
    }`,
    `${t('settings.sections.system.toggles.systemProxy')}: ${
      verge?.enable_system_proxy
        ? t('shared.statuses.enabled')
        : t('shared.statuses.disabled')
    }`,
  ].join(' · ')

  return (
    <BaseDialog
      open={open}
      title={t('settings.modals.easytier.title')}
      okBtn={t('shared.actions.close')}
      disableCancel
      disableOk={loading}
      contentSx={{ width: { xs: 320, sm: 460 } }}
      onOk={() => setOpen(false)}
      onClose={() => setOpen(false)}
    >
      <Typography variant="body2" color="text.secondary">
        {t('settings.modals.easytier.description')}
      </Typography>
      <Typography
        variant="caption"
        color="text.secondary"
        sx={{ display: 'block', mt: 1 }}
      >
        {globalContext}
      </Typography>

      {!isTunModeAvailable && (
        <Typography variant="body2" color="warning.main" sx={{ mt: 1 }}>
          {t('settings.modals.easytier.tunUnavailable')}
        </Typography>
      )}

      {!loading && outbounds.length === 0 && (
        <Typography variant="body2" sx={{ mt: 2 }}>
          {t('settings.modals.easytier.empty')}
        </Typography>
      )}

      <List dense disablePadding>
        {outbounds.map((outbound) => (
          <ListItem key={outbound.name} disableGutters>
            <ListItemText
              primary={outbound.name}
              secondary={t('settings.modals.easytier.switchHint')}
            />
            <Switch
              edge="end"
              checked={outbound.tun}
              disabled={!isTunModeAvailable || updating === outbound.name}
              slotProps={{
                input: {
                  'aria-label': t('settings.modals.easytier.switchLabel', {
                    name: outbound.name,
                  }),
                },
              }}
              onChange={() => void handleToggle(outbound)}
            />
          </ListItem>
        ))}
      </List>

      <Box sx={{ mt: 1 }}>
        <Typography variant="caption" color="text.secondary">
          {t('settings.modals.easytier.scope')}
        </Typography>
      </Box>
    </BaseDialog>
  )
}
