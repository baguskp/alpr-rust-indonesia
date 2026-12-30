import { useEffect, useState, type ReactNode } from 'react'
import { AlertCircle, KeyRound, Loader2 } from 'lucide-react'
import { AxiosError } from 'axios'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { AXIOS_INSTANCE } from '@/lib/rust_api/custom-axios'
import { useAuthStore } from '@/src/store/useAuthStore'

type CurrentUser = {
  id: number
  username: string
}

type LoginResponse = {
  token: string
  must_change_password: boolean
}

export function ChangePasswordDialog({
  required = false,
  trigger,
  open: controlledOpen,
  onOpenChange,
  showTrigger = true,
}: {
  required?: boolean
  trigger?: ReactNode
  open?: boolean
  onOpenChange?: (open: boolean) => void
  showTrigger?: boolean
}) {
  const { logout, setCredentials } = useAuthStore()
  const [internalOpen, setInternalOpen] = useState(required)
  const isControlled = controlledOpen !== undefined
  const open = isControlled ? controlledOpen : internalOpen
  const updateOpen = (nextOpen: boolean) => {
    if (required && !nextOpen) return
    if (!isControlled) setInternalOpen(nextOpen)
    onOpenChange?.(nextOpen)
  }
  const [newPassword, setNewPassword] = useState('')
  const [confirmation, setConfirmation] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [isPending, setIsPending] = useState(false)

  useEffect(() => {
    if (required && !isControlled) setInternalOpen(true)
  }, [isControlled, required])

  const submit = async () => {
    setError(null)
    if (newPassword.length < 8) {
      setError('Password minimal 8 karakter.')
      return
    }
    if (newPassword !== confirmation) {
      setError('Konfirmasi password tidak sama.')
      return
    }

    setIsPending(true)
    let passwordChanged = false
    try {
      const { data: currentUser } = await AXIOS_INSTANCE.get<CurrentUser>('/api/auth/me')
      await AXIOS_INSTANCE.put(`/api/users/${currentUser.id}/password`, {
        new_password: newPassword,
      })
      passwordChanged = true
      const { data: login } = await AXIOS_INSTANCE.post<LoginResponse>('/api/auth/login', {
        username: currentUser.username,
        password: newPassword,
      })
      setCredentials(login.token, currentUser.username, login.must_change_password)
      setNewPassword('')
      setConfirmation('')
      updateOpen(false)
    } catch (caught) {
      const errorResponse = caught instanceof AxiosError ? caught.response?.data?.error : null
      setError(typeof errorResponse === 'string' ? errorResponse : 'Password gagal diubah.')
      if (passwordChanged) {
        logout()
        setError('Password sudah diubah. Silakan masuk kembali.')
      }
    } finally {
      setIsPending(false)
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={updateOpen}
    >
      {!required && showTrigger && (
        <DialogTrigger>
          {trigger ?? (
            <Button variant="ghost" size="sm" className="gap-1.5 text-xs sm:text-sm shrink-0">
              <KeyRound className="h-4 w-4" />
              <span className="hidden sm:inline">Password</span>
            </Button>
          )}
        </DialogTrigger>
      )}
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{required ? 'Ganti password sementara' : 'Ganti password'}</DialogTitle>
          <DialogDescription>
            Gunakan password baru minimal 8 karakter. Password tidak disimpan di browser.
          </DialogDescription>
        </DialogHeader>
        {error && (
          <div role="alert" className="flex gap-2 rounded-md border border-destructive/30 bg-destructive/10 p-3 text-sm text-destructive">
            <AlertCircle className="h-4 w-4 shrink-0" />
            <span>{error}</span>
          </div>
        )}
        <div className="space-y-4">
          <div className="space-y-2">
            <Label htmlFor="new-password">Password baru</Label>
            <Input
              id="new-password"
              type="password"
              autoComplete="new-password"
              value={newPassword}
              onChange={(event) => setNewPassword(event.target.value)}
            />
          </div>
          <div className="space-y-2">
            <Label htmlFor="confirm-password">Ulangi password</Label>
            <Input
              id="confirm-password"
              type="password"
              autoComplete="new-password"
              value={confirmation}
              onChange={(event) => setConfirmation(event.target.value)}
            />
          </div>
        </div>
        <DialogFooter>
          {!required && <Button variant="outline" onClick={() => updateOpen(false)}>Batal</Button>}
          <Button onClick={submit} disabled={isPending}>
            {isPending && <Loader2 className="mr-2 h-4 w-4 animate-spin" />}
            Simpan password
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
