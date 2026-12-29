import { create } from 'zustand'
import { queryClient } from '../main';
import { normalizeRole, type UserRole } from '@/lib/auth-access-utils'

interface AuthState {
  token: string | null
  username: string | null
  role: UserRole | null
  isAuthenticated: boolean
  isAdmin: boolean
  isOperator: boolean
  isViewer: boolean
  mustChangePassword: boolean
  setCredentials: (token: string, username?: string, mustChangePassword?: boolean) => void
  logout: () => void
}

const parseJwtPayload = (token: string | null): Record<string, any> | null => {
  if (!token) return null
  try {
    const payloadBase64 = token.split('.')[1]
    if (!payloadBase64) return null

    const base64 = payloadBase64.replace(/-/g, '+').replace(/_/g, '/')
    return JSON.parse(atob(base64))
  } catch {
    return null
  }
}

/**
 * Helper to check if a JWT token is expired.
 */
const isTokenExpired = (token: string | null): boolean => {
  const payload = parseJwtPayload(token)
  if (!payload) return true

  if (!payload.exp) return true

  return Date.now() >= payload.exp * 1000
}

/**
 * Helper to extract `is_admin` claim from token.
 */
const roleFromToken = (token: string | null): UserRole | null => {
  const payload = parseJwtPayload(token)
  if (!payload) return null
  return normalizeRole(payload.role, Boolean(payload.is_admin))
}

/**
 * Utility to get valid initial auth state from localStorage
 */
const getInitialAuthState = () => {
  const token = localStorage.getItem('token')
  const username = localStorage.getItem('username')
  const mustChangePassword = localStorage.getItem('must_change_password') === 'true'

  if (token && !isTokenExpired(token)) {
    return {
      token,
      username,
      role: roleFromToken(token),
      isAuthenticated: true,
      isAdmin: roleFromToken(token) === 'admin',
      isOperator: roleFromToken(token) === 'admin' || roleFromToken(token) === 'operator',
      isViewer: roleFromToken(token) === 'viewer',
      mustChangePassword,
    }
  }

  localStorage.removeItem('token')
  localStorage.removeItem('username')

  return {
    token: null,
    username: null,
    role: null,
    isAuthenticated: false,
    isAdmin: false,
    isOperator: false,
    isViewer: false,
    mustChangePassword: false,
  }
}

export const useAuthStore = create<AuthState>((set) => ({
  ...getInitialAuthState(),

  setCredentials: (token, username, mustChangePassword = false) => {
    localStorage.setItem('token', token)
    localStorage.setItem('must_change_password', String(mustChangePassword))
    if (username) localStorage.setItem('username', username)
    const role = roleFromToken(token)
    set({
      token,
      username: username ?? null,
      role,
      isAuthenticated: true,
      isAdmin: role === 'admin',
      isOperator: role === 'admin' || role === 'operator',
      isViewer: role === 'viewer',
      mustChangePassword,
    })
  },

  logout: () => {
    localStorage.removeItem('token')
    localStorage.removeItem('username')
    localStorage.removeItem('must_change_password')
    set({
      token: null,
      username: null,
      role: null,
      isAuthenticated: false,
      isAdmin: false,
      isOperator: false,
      isViewer: false,
      mustChangePassword: false,
    })
  },
}))

useAuthStore.subscribe((state, prevState) => {
  // Update QueryClient default options dynamically
  queryClient.setDefaultOptions({
    queries: {
      enabled: state.isAuthenticated,
    },
  })

  // When user logs in, invalidate/refetch pending queries
  if (state.isAuthenticated && !prevState.isAuthenticated) {
    queryClient.invalidateQueries()
  }

  // When user logs out, clear cached sensitive data
  if (!state.isAuthenticated && prevState.isAuthenticated) {
    queryClient.clear()
  }
})