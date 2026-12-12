import { motion } from 'motion/react'
import type { HTMLAttributes } from 'react'

import { cn } from '@/lib/utils'

export interface Music2IconProps extends HTMLAttributes<HTMLDivElement> {
  size?: number
  isHovered?: boolean
}

export function Music2Icon({ className, size = 28, isHovered, ...props }: Music2IconProps) {
  return (
    <div className={cn(className)} {...props}>
      <motion.svg
        animate={{ y: isHovered ? -1 : 0 }}
        transition={{ duration: 0.18, ease: 'easeOut' }}
        fill="none"
        height={size}
        stroke="currentColor"
        strokeLinecap="round"
        strokeLinejoin="round"
        strokeWidth="2"
        viewBox="0 0 24 24"
        width={size}
        xmlns="http://www.w3.org/2000/svg"
        aria-hidden
      >
        <path d="M9 18V5l12-2v13" />
        <circle cx="6" cy="18" r="3" />
        <circle cx="18" cy="16" r="3" />
      </motion.svg>
    </div>
  )
}
