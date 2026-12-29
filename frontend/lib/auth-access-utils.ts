export type UserRole = 'admin' | 'operator' | 'viewer'

export const normalizeRole = (value: unknown, legacyIsAdmin = false): UserRole => {
  if (value === 'admin' || value === 'operator' || value === 'viewer') return value
  if (value === undefined || value === null || value === '') {
    return legacyIsAdmin ? 'admin' : 'operator'
  }
  return 'viewer'
}

export const roleLabel = (role: UserRole): string =>
  role.charAt(0).toUpperCase() + role.slice(1)

export const canManageSettings = (role: UserRole): boolean => role === 'admin'

export const canOperate = (role: UserRole): boolean => role === 'admin' || role === 'operator'
