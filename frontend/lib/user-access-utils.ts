import type { UserRole } from './auth-access-utils'

export const defaultNewUserRole: UserRole = 'viewer'

export const canDeactivateUser = ({ self, lastActiveAdmin }: { self: boolean; lastActiveAdmin: boolean }): boolean =>
  !self && !lastActiveAdmin

export const accountStatusLabel = (active: boolean): string => active ? 'Aktif' : 'Nonaktif'
