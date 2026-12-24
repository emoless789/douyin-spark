import type { ButtonHTMLAttributes, ReactNode } from 'react'
import { LoaderCircle } from 'lucide-react'
import { motion } from 'motion/react'
import { buttonStyles, squareButtonStyles } from '../../lib/styles'
import type { ButtonSize, ButtonVariant } from '../../lib/styles'
import { cn } from '../../lib/utils'

export function Button({
  variant = 'secondary',
  size = 'base',
  square = false,
  loading = false,
  iconLeft,
  iconRight,
  children,
  className,
  disabled,
  type = 'button',
  ...rest
}: {
  variant?: ButtonVariant
  size?: ButtonSize
  square?: boolean
  loading?: boolean
  iconLeft?: ReactNode
  iconRight?: ReactNode
} & Omit<
  ButtonHTMLAttributes<HTMLButtonElement>,
  'onDrag' | 'onDragStart' | 'onDragEnd' | 'onDragEnter' | 'onDragLeave' | 'onDragOver' | 'onDrop' | 'onAnimationStart' | 'onAnimationEnd' | 'onAnimationIteration'
>) {
  return (
    <motion.button
      data-slot="button"
      whileTap={disabled || loading ? undefined : { scale: 0.97 }}
      transition={{ type: 'spring', duration: 0.25, bounce: 0.3 }}
      type={type}
      className={cn(
        square ? squareButtonStyles(variant, size) : buttonStyles(variant, size),
        className,
      )}
      aria-busy={loading || undefined}
      disabled={disabled || loading}
      {...rest}
    >
      <span
        className={cn(
          'inline-flex items-center gap-1.5 transition-[opacity,filter,translate] duration-150 ease-in-out motion-reduce:transition-none',
          loading && 'translate-y-1.5 opacity-0 blur-[1px]',
        )}
      >
        {iconLeft}
        {children != null && <span>{children}</span>}
        {iconRight}
      </span>
      {loading && (
        <span className="pointer-events-none absolute inset-0 flex items-center justify-center">
          <LoaderCircle className="size-4 animate-spin" aria-hidden="true" />
        </span>
      )}
    </motion.button>
  )
}
