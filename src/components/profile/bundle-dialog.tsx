import {
  ArrowDownwardRounded,
  ArrowUpwardRounded,
  DeleteOutlineRounded,
  EditRounded,
  RefreshRounded,
  WarningAmberRounded,
} from '@mui/icons-material'
import {
  Box,
  Button,
  Chip,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  Divider,
  IconButton,
  List,
  ListItem,
  Typography,
} from '@mui/material'
import { useTranslation } from 'react-i18next'

import type {
  BundleMemberView,
  BundleView,
  ConflictEntry,
} from '@/services/bindings'

import { isDefaultBundleName } from './bundle-constants'
import { bundleRefreshTime } from './bundle-time'
import {
  type BundleDraftMember,
  conflictMessage,
  conflictRowKey,
  diffMembers,
  numberedMembers,
} from './use-profile-bundle'

interface MemberOrderControlsProps {
  index: number
  count: number
  name: string
  busy: boolean
  onMoveMember: (index: number, delta: -1 | 1) => void
}

function MemberOrderControls({
  index,
  count,
  name,
  busy,
  onMoveMember,
}: MemberOrderControlsProps) {
  const { t } = useTranslation()
  const upLabel = t('bundle.page.actions.moveUp', { name })
  const downLabel = t('bundle.page.actions.moveDown', { name })
  return (
    <>
      <IconButton
        size="small"
        aria-label={upLabel}
        title={upLabel}
        disabled={busy || index === 0}
        onClick={() => onMoveMember(index, -1)}
      >
        <ArrowUpwardRounded fontSize="small" />
      </IconButton>
      <IconButton
        size="small"
        aria-label={downLabel}
        title={downLabel}
        disabled={busy || index === count - 1}
        onClick={() => onMoveMember(index, 1)}
      >
        <ArrowDownwardRounded fontSize="small" />
      </IconButton>
    </>
  )
}

interface DetailsProps {
  open: boolean
  view: BundleView | null
  conflicts: ConflictEntry[]
  busy: boolean
  onClose: () => void
  onEditMembers: () => void
  onRefresh: () => void
  onDelete: () => void
}

export function BundleDetailsDialog({
  open,
  view,
  conflicts,
  busy,
  onClose,
  onEditMembers,
  onRefresh,
  onDelete,
}: DetailsProps) {
  const { t } = useTranslation()

  if (!view) return null

  const displayName = isDefaultBundleName(view.name)
    ? t('bundle.page.defaultName')
    : view.name
  const refreshed = bundleRefreshTime(view.generated_at)

  return (
    <Dialog open={open} onClose={onClose} maxWidth="sm" fullWidth>
      <DialogTitle>{t('bundle.page.details.title')}</DialogTitle>
      <DialogContent>
        <Box
          sx={{
            display: 'flex',
            alignItems: 'center',
            gap: 1,
            flexWrap: 'wrap',
            mb: 1,
          }}
        >
          <Typography variant="h6" component="span">
            {displayName}
          </Typography>
          <Chip
            size="small"
            label={t('bundle.components.members', {
              count: view.members.length,
            })}
          />
          {view.stale && (
            <Chip
              size="small"
              color="warning"
              icon={<WarningAmberRounded />}
              label={t('bundle.components.stale')}
            />
          )}
        </Box>
        <Typography
          variant="caption"
          color="text.secondary"
          title={refreshed.absolute ?? undefined}
          sx={{ display: 'block', mb: 1 }}
        >
          {refreshed.relative
            ? t('bundle.components.refreshed', {
                time: refreshed.relative,
              })
            : t('bundle.components.refreshedUnknown')}
        </Typography>
        {view.stale && (
          <Typography variant="body2" color="warning.main" sx={{ mb: 1 }}>
            {t('bundle.page.details.stale')}
          </Typography>
        )}

        <Typography variant="subtitle2" sx={{ mt: 1, mb: 0.5 }}>
          {t('bundle.page.details.members')}
        </Typography>
        <List dense disablePadding>
          {numberedMembers(view.members).map(({ member, position }) => (
            <ListItem
              key={member.uid}
              disableGutters
              sx={{ display: 'flex', alignItems: 'center', gap: 1, py: 0.25 }}
            >
              <Typography
                variant="body2"
                sx={{ minWidth: 0, flex: 1, wordBreak: 'break-all' }}
              >
                {position}. {member.name}
              </Typography>
              {member.kind === 'missing' && (
                <Chip
                  size="small"
                  color="error"
                  label={t('bundle.page.details.missing')}
                />
              )}
            </ListItem>
          ))}
        </List>

        <Divider sx={{ my: 1 }} />
        <Typography variant="subtitle2" sx={{ mb: 0.5 }}>
          {t('bundle.page.details.conflicts')}
        </Typography>
        {conflicts.length === 0 ? (
          <Typography variant="body2" color="text.secondary">
            {t('bundle.page.details.noConflicts')}
          </Typography>
        ) : (
          <Box sx={{ maxHeight: 180, overflow: 'auto' }}>
            {conflicts.map((conflict, index) => (
              <Typography
                key={conflictRowKey(conflict, index)}
                variant="caption"
                sx={{ display: 'block' }}
              >
                {conflictMessage(t, conflict)}
              </Typography>
            ))}
          </Box>
        )}
      </DialogContent>
      <DialogActions>
        <Button
          startIcon={<EditRounded />}
          onClick={onEditMembers}
          disabled={busy}
        >
          {t('bundle.page.actions.editMembers')}
        </Button>
        <Button
          startIcon={<RefreshRounded />}
          aria-label={t('bundle.page.actions.refresh')}
          onClick={onRefresh}
          disabled={busy}
        >
          {t('bundle.page.actions.refresh')}
        </Button>
        <Button
          color="error"
          startIcon={<DeleteOutlineRounded />}
          onClick={onDelete}
          disabled={busy}
        >
          {t('bundle.page.actions.delete')}
        </Button>
        <Button variant="contained" onClick={onClose} disabled={busy}>
          {t('shared.actions.close')}
        </Button>
      </DialogActions>
    </Dialog>
  )
}

interface ConfirmProps {
  open: boolean
  mode: 'create' | 'overwrite'
  members: BundleDraftMember[]
  currentMembers: BundleMemberView[]
  busy: boolean
  onCancel: () => void
  onConfirm: () => void
  onMoveMember: (index: number, delta: -1 | 1) => void
}

const DIFF_LABEL_KEYS = {
  added: 'bundle.page.diff.added',
  moved: 'bundle.page.diff.moved',
  removed: 'bundle.page.diff.removed',
  unchanged: 'bundle.page.diff.unchanged',
} as const

const DIFF_COLORS = {
  added: 'success.main',
  moved: 'warning.main',
  removed: 'error.main',
  unchanged: 'text.secondary',
} as const

export function BundleConfirmDialog({
  open,
  mode,
  members,
  currentMembers,
  busy,
  onCancel,
  onConfirm,
  onMoveMember,
}: ConfirmProps) {
  const { t } = useTranslation()

  if (mode === 'overwrite') {
    const rows = diffMembers(members, currentMembers)
    return (
      <Dialog open={open} onClose={onCancel} maxWidth="sm" fullWidth>
        <DialogTitle>{t('bundle.page.confirm.overwrite.title')}</DialogTitle>
        <DialogContent>
          <Typography variant="body2" sx={{ mb: 1 }}>
            {t('bundle.page.confirm.overwrite.message')}
          </Typography>
          <Typography variant="subtitle2" sx={{ mb: 0.5 }}>
            {t('bundle.page.details.members')}
          </Typography>
          <List dense disablePadding>
            {rows.map(({ member, status }, index) => (
              <ListItem
                key={member.uid}
                disableGutters
                sx={{ display: 'flex', alignItems: 'center', gap: 1, py: 0.25 }}
              >
                <Typography
                  variant="body2"
                  sx={{ minWidth: 0, flex: 1, wordBreak: 'break-all' }}
                >
                  {status === 'removed'
                    ? member.name
                    : `${index + 1}. ${member.name}`}
                </Typography>
                <Typography
                  variant="caption"
                  sx={{ color: DIFF_COLORS[status] }}
                >
                  {t(DIFF_LABEL_KEYS[status])}
                </Typography>
                {status !== 'removed' && (
                  <MemberOrderControls
                    index={index}
                    count={members.length}
                    name={member.name}
                    busy={busy}
                    onMoveMember={onMoveMember}
                  />
                )}
              </ListItem>
            ))}
          </List>
        </DialogContent>
        <DialogActions>
          <Button onClick={onCancel} disabled={busy}>
            {t('shared.actions.cancel')}
          </Button>
          <Button variant="contained" onClick={onConfirm} loading={busy}>
            {t('bundle.page.batch.update')}
          </Button>
        </DialogActions>
      </Dialog>
    )
  }

  return (
    <Dialog open={open} onClose={onCancel} maxWidth="sm" fullWidth>
      <DialogTitle>{t('bundle.page.confirm.create.title')}</DialogTitle>
      <DialogContent>
        <Typography variant="body2" sx={{ mb: 1 }}>
          {t('bundle.page.confirm.create.message')}
        </Typography>
        <Typography variant="subtitle2" sx={{ mb: 0.5 }}>
          {t('bundle.page.details.members')}
        </Typography>
        <List dense disablePadding>
          {numberedMembers(members).map(({ member, position }) => (
            <ListItem
              key={member.uid}
              disableGutters
              sx={{ display: 'flex', alignItems: 'center', gap: 1, py: 0.25 }}
            >
              <Typography
                variant="body2"
                sx={{ minWidth: 0, flex: 1, wordBreak: 'break-all' }}
              >
                {position}. {member.name}
              </Typography>
              <MemberOrderControls
                index={position - 1}
                count={members.length}
                name={member.name}
                busy={busy}
                onMoveMember={onMoveMember}
              />
            </ListItem>
          ))}
        </List>
      </DialogContent>
      <DialogActions>
        <Button onClick={onCancel} disabled={busy}>
          {t('shared.actions.cancel')}
        </Button>
        <Button variant="contained" onClick={onConfirm} loading={busy}>
          {t('bundle.page.batch.create')}
        </Button>
      </DialogActions>
    </Dialog>
  )
}
