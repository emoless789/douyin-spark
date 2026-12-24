import type { Transition, Variants } from 'motion/react'

/** 品牌缓动：与 DESIGN.md 的 --ease-spring / --ease-exit 保持一致 */
export const EASE_OUT: [number, number, number, number] = [0.22, 1, 0.36, 1]
export const EASE_IN: [number, number, number, number] = [0.32, 0, 0.67, 0]

/** 弹簧过渡：弹层、抽屉、Toast 的默认手感 */
export const SPRING_SOFT: Transition = { type: 'spring', duration: 0.42, bounce: 0.16 }
export const SPRING_POP: Transition = { type: 'spring', duration: 0.4, bounce: 0.22 }

/** 路由切换时整页的淡入上移 */
export const pageVariants: Variants = {
  initial: { opacity: 0, y: 10 },
  animate: { opacity: 1, y: 0, transition: { duration: 0.34, ease: EASE_OUT } },
  exit: { opacity: 0, y: -6, transition: { duration: 0.14, ease: EASE_IN } },
}

/** 子项进入：用于 stagger 容器内的卡片、列表行 */
export const listItem: Variants = {
  hidden: { opacity: 0, y: 10 },
  show: { opacity: 1, y: 0, transition: { duration: 0.32, ease: EASE_OUT } },
}

/** 更明显的上浮进入：用于页面主视觉块 */
export const fadeUpItem: Variants = {
  hidden: { opacity: 0, y: 16 },
  show: { opacity: 1, y: 0, transition: { duration: 0.4, ease: EASE_OUT } },
}

export function staggerContainer(stagger = 0.05, delayChildren = 0): Variants {
  return {
    hidden: {},
    show: { transition: { staggerChildren: stagger, delayChildren } },
  }
}
