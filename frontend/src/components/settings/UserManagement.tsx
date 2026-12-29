import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { AxiosError } from 'axios'

import { Card, CardContent, CardHeader, CardTitle, CardDescription } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios'
import { useAuthStore } from '@/src/store/useAuthStore'
import { roleLabel, type UserRole } from '@/lib/auth-access-utils'
import { canDeactivateUser, defaultNewUserRole } from '@/lib/user-access-utils'

type User = {
  id: number
  username: string
  role: UserRole
  active: boolean
  must_change_password: boolean
}

type ApiError = { error?: string }

const errorMessage = (error: unknown): string => {
  if (error instanceof AxiosError) {
    const message = (error.response?.data as ApiError | undefined)?.error
    if (message) return message
  }
  return 'Permintaan gagal. Coba lagi.'
}

export default function UserManagement() {
  const queryClient = useQueryClient()
  const { username: currentUsername } = useAuthStore()
  const [newUser, setNewUser] = useState('')
  const [newPassword, setNewPassword] = useState('')
  const [newRole, setNewRole] = useState<UserRole>(defaultNewUserRole)
  const [formError, setFormError] = useState<string | null>(null)
  const [resetTarget, setResetTarget] = useState<User | null>(null)
  const [statusTarget, setStatusTarget] = useState<User | null>(null)
  const [resetPassword, setResetPassword] = useState('')
  const [resetError, setResetError] = useState<string | null>(null)

  const usersQuery = useQuery({
    queryKey: ['user-access', 'users'],
    queryFn: async () => (await AXIOS_INSTANCE.get<User[]>('/api/users')).data,
  })

  const invalidateUsers = () => queryClient.invalidateQueries({ queryKey: ['user-access', 'users'] })
  const createMutation = useMutation({
    mutationFn: async () => {
      const response = await AXIOS_INSTANCE.post<User>('/api/users', {
        username: newUser.trim(),
        password: newPassword,
        role: newRole,
      })
      return response.data
    },
    onSuccess: () => {
      invalidateUsers()
      setNewUser('')
      setNewPassword('')
      setNewRole(defaultNewUserRole)
      setFormError(null)
    },
    onError: (error) => setFormError(errorMessage(error)),
  })

  const updateRoleMutation = useMutation({
    mutationFn: async ({ id, role }: { id: number; role: UserRole }) =>
      (await AXIOS_INSTANCE.patch<User>(`/api/users/${id}/role`, { role })).data,
    onSuccess: invalidateUsers,
    onError: (error) => setFormError(errorMessage(error)),
  })

  const updateStatusMutation = useMutation({
    mutationFn: async ({ id, active }: { id: number; active: boolean }) =>
      (await AXIOS_INSTANCE.patch<User>(`/api/users/${id}/status`, { active })).data,
    onSuccess: () => {
      invalidateUsers()
      setStatusTarget(null)
    },
    onError: (error) => setFormError(errorMessage(error)),
  })

  const resetMutation = useMutation({
    mutationFn: async ({ id, password }: { id: number; password: string }) =>
      AXIOS_INSTANCE.put(`/api/users/${id}/password`, {
        new_password: password,
        force_change: true,
      }),
    onSuccess: () => {
      invalidateUsers()
      setResetTarget(null)
      setResetPassword('')
      setResetError(null)
    },
    onError: (error) => setResetError(errorMessage(error)),
  })

  const handleCreate = () => {
    setFormError(null)
    if (!newUser.trim()) return setFormError('Username wajib diisi.')
    if (newPassword.length < 8) return setFormError('Password minimal 8 karakter.')
    createMutation.mutate()
  }

  const handleReset = () => {
    setResetError(null)
    if (!resetTarget) return
    if (resetPassword.length < 8) return setResetError('Password minimal 8 karakter.')
    resetMutation.mutate({ id: resetTarget.id, password: resetPassword })
  }

  return (
    <Card className="w-full h-fit">
      <CardHeader>
        <CardTitle>User Access</CardTitle>
        <CardDescription>Kelola akun Admin, Operator, dan Viewer. Akun dinonaktifkan, bukan dihapus.</CardDescription>
      </CardHeader>
      <CardContent className="space-y-6">
        <div className="space-y-4 rounded-lg border bg-slate-50 p-4">
          <h4 className="text-sm font-semibold">Tambah akun</h4>
          <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
            <div className="space-y-2">
              <Label htmlFor="new-user">Username</Label>
              <Input id="new-user" value={newUser} onChange={(event) => setNewUser(event.target.value)} placeholder="contoh: operator1" />
            </div>
            <div className="space-y-2">
              <Label htmlFor="new-user-password">Password sementara</Label>
              <Input id="new-user-password" type="password" value={newPassword} onChange={(event) => setNewPassword(event.target.value)} placeholder="minimal 8 karakter" />
            </div>
            <div className="space-y-2">
              <Label>Role</Label>
              <Select value={newRole} onValueChange={(value) => value && setNewRole(value as UserRole)}>
                <SelectTrigger><SelectValue placeholder="Role" /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="viewer">Viewer</SelectItem>
                  <SelectItem value="operator">Operator</SelectItem>
                  <SelectItem value="admin">Admin</SelectItem>
                </SelectContent>
              </Select>
            </div>
          </div>
          {formError && <p role="alert" className="text-sm text-destructive">{formError}</p>}
          <Button onClick={handleCreate} disabled={createMutation.isPending} className="w-full">
            {createMutation.isPending ? 'Membuat...' : 'Buat akun'}
          </Button>
        </div>

        <div>
          <h4 className="mb-3 text-sm font-semibold">Akun</h4>
          <div className="space-y-2">
            {usersQuery.isLoading && <p className="text-sm text-muted-foreground">Memuat akun...</p>}
            {usersQuery.isError && <p role="alert" className="text-sm text-destructive">{errorMessage(usersQuery.error)}</p>}
            {usersQuery.data?.map((user) => (
              <div key={user.id} className="flex flex-col gap-3 rounded border bg-white p-3 md:flex-row md:items-center md:justify-between">
                <div className="flex flex-wrap items-center gap-3">
                  <span className="font-medium">{user.username}</span>
                  <span className="rounded bg-slate-100 px-2 py-1 text-xs">{roleLabel(user.role)}</span>
                  <span className={`rounded px-2 py-1 text-xs ${user.active ? 'bg-emerald-100 text-emerald-800' : 'bg-red-100 text-red-800'}`}>
                    {user.active ? 'Aktif' : 'Nonaktif'}
                  </span>
                  {user.must_change_password && <span className="text-xs text-amber-700">Wajib ganti password</span>}
                </div>
                <div className="flex flex-wrap gap-2">
                  <Select value={user.role} onValueChange={(value) => value && updateRoleMutation.mutate({ id: user.id, role: value as UserRole })}>
                    <SelectTrigger className="w-32"><SelectValue /></SelectTrigger>
                    <SelectContent>
                      <SelectItem value="viewer">Viewer</SelectItem>
                      <SelectItem value="operator">Operator</SelectItem>
                      <SelectItem value="admin">Admin</SelectItem>
                    </SelectContent>
                  </Select>
                  <Button size="sm" variant="outline" onClick={() => { setResetTarget(user); setResetPassword(''); setResetError(null) }}>
                    Reset password
                  </Button>
                  <Button
                    size="sm"
                    variant={user.active ? 'destructive' : 'outline'}
                    disabled={updateStatusMutation.isPending || (user.active && !canDeactivateUser({
                      self: user.username === currentUsername,
                      lastActiveAdmin: user.role === 'admin' && (usersQuery.data?.filter((candidate) => candidate.active && candidate.role === 'admin').length ?? 0) <= 1,
                    }))}
                    onClick={() => user.active
                      ? setStatusTarget(user)
                      : updateStatusMutation.mutate({ id: user.id, active: true })}
                  >
                    {user.active ? 'Nonaktifkan' : 'Aktifkan'}
                  </Button>
                </div>
              </div>
            ))}
          </div>
        </div>
      </CardContent>

      <Dialog open={Boolean(resetTarget)} onOpenChange={(open) => { if (!open) setResetTarget(null) }}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Reset password</DialogTitle>
            <DialogDescription>
              {resetTarget?.username} akan menerima password sementara dan wajib menggantinya saat login berikutnya.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-2">
            <Label htmlFor="reset-password">Password sementara</Label>
            <Input id="reset-password" type="password" value={resetPassword} onChange={(event) => setResetPassword(event.target.value)} autoComplete="new-password" />
          </div>
          {resetError && <p role="alert" className="text-sm text-destructive">{resetError}</p>}
          <DialogFooter>
            <Button variant="outline" onClick={() => setResetTarget(null)}>Batal</Button>
            <Button onClick={handleReset} disabled={resetMutation.isPending}>{resetMutation.isPending ? 'Mereset...' : 'Reset password'}</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={Boolean(statusTarget)} onOpenChange={(open) => { if (!open) setStatusTarget(null) }}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Nonaktifkan akun?</DialogTitle>
            <DialogDescription>
              Akun {statusTarget?.username} akan segera kehilangan akses dan sesi aktifnya akan dibatalkan.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setStatusTarget(null)}>Batal</Button>
            <Button
              variant="destructive"
              onClick={() => statusTarget && updateStatusMutation.mutate({ id: statusTarget.id, active: false })}
              disabled={updateStatusMutation.isPending}
            >
              {updateStatusMutation.isPending ? 'Menonaktifkan...' : 'Nonaktifkan'}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  )
}
