import type { HTMLAttributes } from 'react'

import { ChartLineIcon } from '@/components/icons/lucide-animated/chart-line-icon'
import { ChevronLeftIcon } from '@/components/icons/lucide-animated/chevron-left-icon'
import { LayersIcon } from '@/components/icons/lucide-animated/layers-icon'
import { ListMusicIcon } from '@/components/icons/lucide-animated/list-music-icon'
import { Music2Icon } from '@/components/icons/lucide-animated/music-2-icon'
import { PlusIcon } from '@/components/icons/lucide-animated/plus-icon'
import { RoomIcon } from '@/components/icons/lucide-animated/room-icon'
import { SessionsIcon } from '@/components/icons/lucide-animated/sessions-icon'
import { SettingsIcon } from '@/components/icons/lucide-animated/settings-icon'
import { UsersIcon } from '@/components/icons/lucide-animated/users-icon'
import { cn } from '@/lib/utils'

/** ~90% of prior 26px; matches scaled hub tab / Neu button chrome. */
const HUB_TAB_ICON_PX = 23

type HubTabIconProps = {
  className?: string
  /** When set, plays animation when the parent row (e.g. full tab link) is hovered. */
  isHovered?: boolean
} & Omit<HTMLAttributes<HTMLDivElement>, 'children'>

/** Collections / “Sammlungen” — Lucide Animated `layers` */
export function IconHubCollections({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <LayersIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Songs / “Lieder” — Lucide `music-2` notes */
export function IconHubSongs({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <Music2Icon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Setlists — Lucide `list-music` paths, animated (Lucide Animated pattern) */
export function IconHubSetlists({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <ListMusicIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Settings — matches profile menu glyph at hub tab size */
export function IconHubSettings({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <SettingsIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Rooms — an animated room/door icon */
export function IconHubRooms({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <RoomIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Sessions */
export function IconHubSessions({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <SessionsIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Plus — Lucide Animated `plus` */
export function IconHubPlus({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <PlusIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Leave admin — back chevron at hub tab size */
export function IconHubAdminLeave({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <ChevronLeftIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Admin users directory */
export function IconHubAdminUsers({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <UsersIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}

/** Admin metrics dashboard */
export function IconHubAdminMetrics({ className, isHovered, ...rest }: HubTabIconProps) {
  return (
    <ChartLineIcon
      className={cn('inline-flex shrink-0', className)}
      isHovered={isHovered}
      size={HUB_TAB_ICON_PX}
      {...rest}
    />
  )
}
