import type { AppState, Delivery, Schedule, Spark, SparkTone } from './types'
import { dateKey } from './format'
import { translate } from './i18n'
import type { Locale } from './i18n'

const DAY_MS = 86_400_000

export interface SparkCandidate {
  name: string
  douyinId: string
  tone: SparkTone
}

const SPARK_NAMES: Record<Locale, string[]> = {
  zh: ['林深', '七喜', '阿澈', '小鹿'],
  en: ['Lin Shen', 'Qixi', 'A Che', 'Xiaolu'],
}

export function sparkCandidates(locale: Locale = 'zh'): SparkCandidate[] {
  const ids = ['dy_ls_0318', 'dy_qx_0707', 'dy_ac_1129', 'dy_xl_0206']
  const tones: SparkTone[] = ['stone', 'clay', 'sky', 'moss']
  return SPARK_NAMES[locale].map((name, index) => ({
    name,
    douyinId: ids[index],
    tone: tones[index],
  }))
}

export const SPARK_CANDIDATES: SparkCandidate[] = sparkCandidates('zh')

const SEED_FRIENDS: Record<Locale, Array<{ name: string; douyinId: string; tone: SparkTone; streak: number }>> = {
  zh: [
    { name: '陈屿', douyinId: 'dy_cy_1027', tone: 'moss', streak: 231 },
    { name: '周周', douyinId: 'dy_zz_0412', tone: 'sky', streak: 128 },
    { name: '阿梨', douyinId: 'dy_ali_0903', tone: 'clay', streak: 96 },
    { name: '小满', douyinId: 'dy_xm_1120', tone: 'plum', streak: 54 },
    { name: '北北', douyinId: 'dy_bb_0621', tone: 'teal', streak: 17 },
  ],
  en: [
    { name: 'Chen Yu', douyinId: 'dy_cy_1027', tone: 'moss', streak: 231 },
    { name: 'Zhou Zhou', douyinId: 'dy_zz_0412', tone: 'sky', streak: 128 },
    { name: 'A Li', douyinId: 'dy_ali_0903', tone: 'clay', streak: 96 },
    { name: 'Xiao Man', douyinId: 'dy_xm_1120', tone: 'plum', streak: 54 },
    { name: 'Bei Bei', douyinId: 'dy_bb_0621', tone: 'teal', streak: 17 },
  ],
}

const SEED_MESSAGES: Record<Locale, Record<string, string[]>> = {
  zh: {
    'schedule-chenyu': [
      '早呀，今天也顺顺利利。',
      '刚看到一朵很像你的云，拍给你看。',
      '今天忙完记得早点吃饭。',
      '晚安，明天也继续把火花续上。',
    ],
    'schedule-zhouzhou': [
      '午饭吃了没？别又随便对付。',
      '今天有没有发生什么好玩的事？',
      '路过那家奶茶店，又想起你上次点错单。',
      '下班了吗？今天也辛苦啦。',
    ],
    'schedule-ali': [
      '今天降温，出门记得多穿一件。',
      '刚刚听到一首歌，前奏一响就想到你。',
      '今天的晚霞很好看，你那边呢？',
      '明天见，晚安。',
    ],
    'schedule-xiaoman': [
      '在干嘛呀，今天过得怎么样？',
      '刷到一个超好笑的视频，等你上线分享给你。',
      '今晚也要早点睡，别熬太晚。',
      '晚安，明天继续聊天。',
    ],
    'schedule-beibei': [
      '周末要不要一起去逛那家新开的店？',
      '看到一只超可爱的猫，像你头像。',
      '今天风好大，你那边呢？',
    ],
  },
  en: {
    'schedule-chenyu': [
      'Morning! Hope today goes smoothly.',
      'Just saw a cloud that looks like you — sending you a photo.',
      "Don't forget to eat early after you're done today.",
      'Good night — let’s keep the streak going tomorrow.',
    ],
    'schedule-zhouzhou': [
      'Had lunch yet? Don’t just grab something random again.',
      'Anything fun happen today?',
      'Walked past that milk tea shop and remembered your mix-up last time.',
      'Off work yet? You worked hard today.',
    ],
    'schedule-ali': [
      'It’s getting colder today — wear an extra layer.',
      'Heard a song just now and thought of you the moment the intro played.',
      'The sunset is gorgeous tonight. How about over there?',
      'See you tomorrow. Good night.',
    ],
    'schedule-xiaoman': [
      'What are you up to? How was your day?',
      'Found a hilarious video — I’ll share it when you’re online.',
      'Get to bed early tonight, don’t stay up too late.',
      'Good night, let’s talk again tomorrow.',
    ],
    'schedule-beibei': [
      'Want to check out that new shop together this weekend?',
      'Saw an adorable cat that looks just like your profile picture.',
      'It’s so windy today. How about over there?',
    ],
  },
}

const DEMO_NICKNAMES: Record<Locale, string> = {
  zh: '夏夜晚风',
  en: 'Summer Night Breeze',
}

export function allDays(): number[] {
  return [0, 1, 2, 3, 4, 5, 6]
}

function slotOn(base: number, dayOffset: number, time: string): number {
  const [hours, minutes] = time.split(':').map(Number)
  const date = new Date(base)
  date.setDate(date.getDate() + dayOffset)
  date.setHours(hours || 0, minutes || 0, 0, 0)
  return date.getTime()
}

export function buildSeed(now = Date.now(), locale: Locale = 'zh'): Omit<AppState, 'user' | 'douyin'> {
  const startedAt = now - 127 * DAY_MS
  const messages = SEED_MESSAGES[locale]

  const sparkDefs: Array<{ id: string; tone: SparkTone; streak: number; scheduleId: string; time: string; enabled: boolean; enabledOffset?: number }> = [
    { id: 'spark-chenyu', tone: 'moss', streak: 231, scheduleId: 'schedule-chenyu', time: '08:20', enabled: true },
    { id: 'spark-zhouzhou', tone: 'sky', streak: 128, scheduleId: 'schedule-zhouzhou', time: '12:30', enabled: true },
    { id: 'spark-ali', tone: 'clay', streak: 96, scheduleId: 'schedule-ali', time: '18:40', enabled: true },
    { id: 'spark-xiaoman', tone: 'plum', streak: 54, scheduleId: 'schedule-xiaoman', time: '21:30', enabled: true },
    { id: 'spark-beibei', tone: 'teal', streak: 17, scheduleId: 'schedule-beibei', time: '22:10', enabled: false, enabledOffset: -3 },
  ]

  const sparks: Spark[] = sparkDefs.map((def, index) => ({
    id: def.id,
    name: SEED_FRIENDS[locale][index].name,
    douyinId: SEED_FRIENDS[locale][index].douyinId,
    tone: def.tone,
    streak: def.streak,
  }))

  const schedules: Schedule[] = sparkDefs.map((def) => ({
    id: def.scheduleId,
    sparkId: def.id,
    time: def.time,
    days: allDays(),
    messages: messages[def.scheduleId],
    enabled: def.enabled,
    nextIndex: 0,
    createdAt: startedAt,
    enabledAt: startedAt + (def.enabledOffset ?? 0) * DAY_MS,
  }))

  const history: Delivery[] = []
  const counters = new Map<string, number>()

  for (let offset = -5; offset <= 0; offset += 1) {
    schedules.forEach((schedule, scheduleIndex) => {
      if (!schedule.enabled) return
      const slot = slotOn(now, offset, schedule.time)
      if (offset === 0 && slot > now) return
      const slotDay = new Date(slot)
      const sendIndex = counters.get(schedule.id) ?? 0
      counters.set(schedule.id, sendIndex + 1)
      const message = schedule.messages[(sendIndex + scheduleIndex) % schedule.messages.length]
      const failed = offset === -2 && schedule.id === 'schedule-ali'
      history.push({
        id: `delivery-${schedule.id}-${dateKey(slotDay)}`,
        scheduleId: schedule.id,
        sparkId: schedule.sparkId,
        message,
        status: failed ? 'failed' : 'sent',
        scheduledFor: slot,
        sentAt: slot + (failed ? 1_600 : 900),
        ...(failed ? { error: translate(locale, 'seed.errSessionExpired') } : {}),
      })
    })
  }

  // Continue message rotation from where the seeded history left off. Each schedule's
  // history starts at its own offset so the next message follows the same cycle.
  schedules.forEach((schedule, scheduleIndex) => {
    schedule.nextIndex = ((counters.get(schedule.id) ?? 0) + scheduleIndex) % schedule.messages.length
  })

  history.sort((a, b) => b.sentAt - a.sentAt)

  return {
    sparks,
    schedules,
    history,
    prefs: { notifyFailure: true, notifySummary: true },
    startedAt,
  }
}

export const DEMO_ACCOUNT = {
  nickname: DEMO_NICKNAMES.zh,
  douyinId: 'dy_0827_XW',
  method: 'qr' as const,
}

export function demoNickname(locale: Locale): string {
  return DEMO_NICKNAMES[locale]
}
