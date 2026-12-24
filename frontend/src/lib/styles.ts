import { cva } from 'class-variance-authority'

const BUTTON_BASE =
  'relative inline-flex shrink-0 cursor-pointer items-center justify-center gap-1.5 whitespace-nowrap font-medium outline-none select-none transition-[color,background-color,border-color,box-shadow,filter,transform] duration-150 ease-out focus-visible:ring-2 focus-visible:ring-ring/35 aria-invalid:border-destructive disabled:pointer-events-none disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*="size-"])]:size-4'

export const buttonVariants = cva(BUTTON_BASE, {
  variants: {
    variant: {
      /** 主按钮：黑白主色（浅色近黑底白字 / 深色近白底黑字），不使用渐变 */
      brand:
        'bg-primary text-primary-foreground shadow-xs hover:bg-primary/90 active:bg-primary/80 [&_svg]:text-primary-foreground',
      /** 纯色主按钮（shadcn primary） */
      primary:
        'bg-primary text-primary-foreground shadow-xs hover:bg-primary/90 active:bg-primary/80',
      /** 描边白底按钮（对应 Mintlify 登录页的第三方登录按钮） */
      secondary:
        'border border-border bg-card text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground active:bg-accent/70',
      outline:
        'border border-border bg-background text-foreground shadow-xs hover:bg-accent hover:text-accent-foreground',
      tertiary: 'bg-muted text-foreground hover:bg-muted/70',
      ghost: 'text-muted-foreground hover:bg-accent hover:text-foreground',
      destructive:
        'border border-destructive/25 bg-card text-destructive shadow-xs hover:bg-destructive/10 focus-visible:ring-destructive/20',
      link: 'text-brand-strong underline-offset-4 hover:underline',
    },
    size: {
      sm: 'h-7 gap-1.5 rounded-md px-2.5 text-[12.5px]',
      base: 'h-[34px] rounded-lg px-3 text-sm',
      lg: 'h-9 rounded-lg px-3.5 text-sm',
      icon: 'size-7 rounded-md',
      'icon-lg': 'size-[34px] rounded-lg',
    },
  },
  defaultVariants: {
    variant: 'secondary',
    size: 'base',
  },
})

export type ButtonVariant =
  | 'brand'
  | 'primary'
  | 'secondary'
  | 'outline'
  | 'tertiary'
  | 'ghost'
  | 'destructive'
  | 'link'
export type ButtonSize = 'sm' | 'base' | 'lg'

export function buttonStyles(
  variant: ButtonVariant = 'secondary',
  size: ButtonSize = 'base',
  extra = '',
): string {
  return [buttonVariants({ variant, size }), extra].filter(Boolean).join(' ')
}

/** Square icon buttons swap the horizontal padding for an explicit square size. */
export function squareButtonStyles(
  variant: ButtonVariant = 'secondary',
  size: ButtonSize = 'base',
  extra = '',
): string {
  return [
    buttonVariants({ variant, size: size === 'sm' ? 'icon' : 'icon-lg' }),
    'px-0',
    extra,
  ]
    .filter(Boolean)
    .join(' ')
}
