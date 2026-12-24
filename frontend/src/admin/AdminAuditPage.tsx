import { useEffect, useState } from 'react'
import { Card } from '../components/ui'
import { adminApi, fmtTime } from '../lib/adminApi'
import type { AuditPage } from '../lib/adminApi'
import { errorMessage, isUnauthorized } from '../lib/api'
import { ErrorLine, Pager } from './shared'

const ACTION_LABEL: Record<string, string> = {
  'admin.login': '管理员登录',
  'admin.login_failed': '管理员登录失败',
  'user.disable': '停用用户',
  'user.enable': '启用用户',
  'user.reset_password': '重置用户密码',
  'user.revoke_sessions': '撤销用户会话',
  'schedule.toggle': '切换定时任务',
  'email.update': '修改邮件验证码配置',
  'email.test': '测试发送邮件',
}

const PAGE_SIZE = 50

export function AdminAuditPage({ onAuthLost }: { onAuthLost: () => void }) {
  const [page, setPage] = useState(1)
  const [data, setData] = useState<AuditPage | null>(null)
  const [error, setError] = useState('')

  useEffect(() => {
    let cancelled = false
    adminApi
      .audit(page, PAGE_SIZE)
      .then((result) => {
        if (cancelled) return
        setData(result)
        setError('')
      })
      .catch((err: unknown) => {
        if (cancelled) return
        if (isUnauthorized(err)) onAuthLost()
        else setError(errorMessage(err))
      })
    return () => {
      cancelled = true
    }
  }, [page, onAuthLost])

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="m-0 text-xl font-semibold tracking-tight">审计日志</h1>
        <p className="mt-1 text-[13px] text-muted-foreground">记录所有管理员的登录与管理操作，按时间倒序。</p>
      </div>
      <ErrorLine message={error} />
      <Card className="overflow-hidden p-0">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[760px] border-collapse text-left text-[13px]">
            <thead className="bg-muted/50 text-[12px] text-muted-foreground">
              <tr>
                <th className="px-4 py-2.5 font-medium">时间</th>
                <th className="px-4 py-2.5 font-medium">管理员</th>
                <th className="px-4 py-2.5 font-medium">操作</th>
                <th className="px-4 py-2.5 font-medium">对象</th>
                <th className="px-4 py-2.5 font-medium">详情</th>
              </tr>
            </thead>
            <tbody>
              {data?.items.map((item) => (
                <tr key={item.id} className="border-t border-border align-top">
                  <td className="px-4 py-2.5 whitespace-nowrap text-muted-foreground tabular-nums">{fmtTime(item.at)}</td>
                  <td className="px-4 py-2.5">{item.actor}</td>
                  <td className="px-4 py-2.5 whitespace-nowrap">{ACTION_LABEL[item.action] ?? item.action}</td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-muted-foreground break-all">{item.target || '—'}</td>
                  <td className="px-4 py-2.5 text-[12.5px] text-muted-foreground break-all">{item.detail || '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {data && data.items.length === 0 && (
          <p className="m-0 px-4 py-10 text-center text-[13px] text-muted-foreground">暂无记录</p>
        )}
        {data && (
          <div className="border-t border-border">
            <Pager page={data.page} pageSize={data.pageSize} total={data.total} onPage={setPage} />
          </div>
        )}
      </Card>
    </div>
  )
}
