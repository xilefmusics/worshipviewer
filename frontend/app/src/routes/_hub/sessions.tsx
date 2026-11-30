import { createFileRoute, redirect } from '@tanstack/react-router'

export const Route = createFileRoute('/_hub/sessions')({
  beforeLoad: () => {
    throw redirect({
      to: '/settings',
      search: { tab: 'connections' },
      replace: true,
    })
  },
})
