import { describe, expect, it } from 'vitest'

import type { User } from '@/api/session'
import { emailInitials, resolveAvatarPlan } from '@/lib/user-avatar'

function user(partial: Partial<User> & Pick<User, 'email' | 'id'>): User {
  const { email, id, ...rest } = partial
  return {
    created_at: '2020-01-01T00:00:00Z',
    role: 'default',
    has_profile_picture: false,
    has_uploaded_profile_picture: false,
    email,
    id,
    ...rest,
  }
}

describe('emailInitials', () => {
  it('uses first two letters uppercased', () => {
    expect(emailInitials('xilef@test.com')).toBe('XI')
    expect(emailInitials('ab')).toBe('AB')
  })

  it('handles short email', () => {
    expect(emailInitials('a')).toBe('A')
    expect(emailInitials('')).toBe('?')
  })
})

describe('resolveAvatarPlan', () => {
  it('returns the user ID when a picture is available', () => {
    expect(
      resolveAvatarPlan(
        user({
          id: '1',
          email: 'a@b.c',
          has_profile_picture: true,
        }),
      ),
    ).toEqual({ type: 'profile_picture', userId: '1' })
  })

  it('returns none when nothing set', () => {
    expect(resolveAvatarPlan(user({ id: '1', email: 'a@b.c' }))).toEqual({ type: 'none' })
  })
})
