import { createFileRoute } from '@tanstack/react-router'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { sanitizeAppRedirect } from '@/lib/returnTo'

export const Route = createFileRoute('/oauth/login-confirm')({
  component: McpLoginConfirmationPage,
})

type LoginConfirmation = { redirect_to: string }

function McpLoginConfirmationPage() {
  const { t } = useTranslation()
  const [pending, setPending] = useState(false)
  const [error, setError] = useState(false)

  async function confirmLogin() {
    setPending(true)
    setError(false)
    try {
      const response = await fetch('/auth/login/confirm', {
        method: 'POST',
        credentials: 'same-origin',
      })
      if (!response.ok) throw new Error('Could not confirm sign-in')
      const result = (await response.json()) as LoginConfirmation
      globalThis.location.assign(sanitizeAppRedirect(result.redirect_to, '/'))
    } catch {
      setError(true)
      setPending(false)
    }
  }

  return (
    <main className="flex min-h-dvh items-center justify-center bg-[var(--color-bg)] p-4">
      <Card className="w-full max-w-lg">
        <CardHeader>
          <CardTitle>{t('oauthLoginConfirm.title')}</CardTitle>
          <CardDescription>{t('oauthLoginConfirm.description')}</CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-5">
          {error ? (
            <p role="alert" className="text-sm text-[var(--color-danger)]">
              {t('oauthLoginConfirm.failed')}
            </p>
          ) : null}
          <Button type="button" className="self-end" disabled={pending} onClick={() => void confirmLogin()}>
            {pending ? t('oauthLoginConfirm.pending') : t('oauthLoginConfirm.confirm')}
          </Button>
        </CardContent>
      </Card>
    </main>
  )
}
