//! Localizes API error messages to the language the client asked for.
//!
//! Handlers build their errors in Chinese, which stays the default. When a
//! request carries an English `Accept-Language`, [`localize`] swaps a message
//! for its English text. Messages without a translation are returned as-is.

use axum::extract::Request;
use axum::http::HeaderMap;
use axum::http::header::ACCEPT_LANGUAGE;
use axum::middleware::Next;
use axum::response::Response;

tokio::task_local! {
    static REQUEST_LOCALE: &'static str;
}

/// Records the request's locale for the duration of the request, so error
/// responses built anywhere below it can be localized.
pub async fn locale_scope(req: Request, next: Next) -> Response {
    let locale = locale_from_headers(req.headers());
    REQUEST_LOCALE.scope(locale, next.run(req)).await
}

/// Returns `"en"` when the first `Accept-Language` tag is English, else `"zh"`.
pub fn locale_from_headers(headers: &HeaderMap) -> &'static str {
    let first_tag = headers
        .get(ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|raw| raw.split(',').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if first_tag == "en" || first_tag.starts_with("en-") {
        "en"
    } else {
        "zh"
    }
}

/// Returns `message` in the current request's language. Outside a request, or
/// when no translation exists, the original text is returned.
pub fn localize(message: &str) -> String {
    let english = REQUEST_LOCALE.try_with(|locale| *locale).is_ok_and(|l| l == "en");
    if english {
        if let Some(text) = translate_en(message) {
            return text;
        }
    }
    message.to_string()
}

fn translate_en(message: &str) -> Option<String> {
    if let Some(seconds) = message
        .strip_prefix("操作过于频繁，请约 ")
        .and_then(|rest| rest.strip_suffix(" 秒后再试"))
    {
        return Some(format!(
            "Too many requests. Try again in about {seconds} seconds"
        ));
    }
    if let Some(text) = exact_en(message) {
        return Some(text.to_string());
    }
    // Messages that end in a dynamic detail (an error code, a status, ...).
    PREFIXES_EN
        .iter()
        .find_map(|(zh, en)| message.strip_prefix(zh).map(|rest| format!("{en}{rest}")))
}

const PREFIXES_EN: &[(&str, &str)] = &[
    (
        "登录尝试次数过多，当前已被抖音限流，暂时无法登录：",
        "Too many login attempts. Douyin has temporarily rate-limited sign-in: ",
    ),
    (
        "登录尝试次数过多，当前已被抖音限流，暂时无法获取验证码：",
        "Too many attempts. Douyin has temporarily rate-limited verification codes: ",
    ),
    (
        "扫码登录已在管理后台关闭",
        "QR code sign-in is disabled in the admin console",
    ),
    (
        "密码登录已在管理后台关闭",
        "Password sign-in is disabled in the admin console",
    ),
    (
        "短信验证码登录已在管理后台关闭",
        "SMS sign-in is disabled in the admin console",
    ),
    (
        "浏览器登录已在管理后台关闭",
        "Browser sign-in is disabled in the admin console",
    ),
    ("发送验证码失败：", "Could not send the verification code: "),
    ("抖音登录失败：", "Douyin sign-in failed: "),
    ("签名服务调用失败：", "Signer call failed: "),
    ("请求邮件接口失败: ", "Failed to call the email API: "),
    ("邮件接口返回 ", "The email API returned "),
    ("创建 HTTP 客户端失败: ", "Failed to create the HTTP client: "),
    ("构造邮件失败: ", "Failed to build the email: "),
    ("连接 SMTP 服务器失败: ", "Failed to connect to the SMTP server: "),
    ("SMTP 发送失败: ", "SMTP send failed: "),
];

fn exact_en(message: &str) -> Option<&'static str> {
    Some(match message {
        // Account and session
        "请先登录" => "Please sign in first",
        "登录已过期，请重新登录" => "Your session has expired. Please sign in again",
        "邮箱或密码不正确" => "Incorrect email or password",
        "该账号已被停用，请联系管理员" => "This account has been disabled. Please contact an administrator",
        "账号不存在" => "Account not found",
        "用户不存在" => "User not found",
        "当前密码不正确" => "Current password is incorrect",
        "昵称不能为空" => "Nickname can't be empty",
        "昵称最多 20 个字符" => "Nickname must be at most 20 characters",
        "昵称太长" => "Nickname is too long",
        "昵称包含无效字符" => "Nickname contains invalid characters",
        "邮箱不能为空" => "Email can't be empty",
        "邮箱格式不正确" => "Invalid email format",
        "邮箱地址包含不支持的字符" => "Email address contains unsupported characters",
        "密码至少需要 6 位" => "Password must be at least 6 characters",
        "密码太长" => "Password is too long",
        "请输入密码" => "Enter your password",

        // Email verification code and sign-up
        "邮箱验证码服务未开启" => "The email verification code service is not enabled",
        "邮箱验证码服务未开启，暂时无法注册" => {
            "The email verification code service is not enabled, so sign-up is unavailable"
        }
        "该邮箱已注册" => "This email is already registered",
        "新邮箱与当前邮箱相同" => "The new email is the same as your current email",
        "请输入 6 位邮箱验证码" => "Enter the 6-digit email code",
        "请先获取邮箱验证码" => "Request an email code first",
        "验证码已过期，请重新获取" => "The code has expired. Request a new one",
        "错误次数过多，请重新获取验证码" => "Too many wrong attempts. Request a new code",
        "验证码不正确" => "Incorrect code",

        // Douyin connection
        "请先连接抖音账号" => "Connect your Douyin account first",
        "请输入抖音账号" => "Enter your Douyin account",
        "账号太长" => "Account is too long",
        "登录方式无效" => "Invalid login method",
        "抖音号太长" => "Douyin ID is too long",
        "请先获取二维码" => "Get a QR code first",
        "请先开始浏览器登录" => "Start browser sign-in first",
        "至少保留一种登录方式" => "Keep at least one sign-in method enabled",
        "浏览器路径太长" => "The browser path is too long",
        "二维码已不存在，请刷新" => "The QR code no longer exists. Refresh and try again",
        "请输入 11 位手机号" => "Enter an 11-digit phone number",
        "请先获取短信验证码" => "Request an SMS code first",
        "手机号与已发送验证码的不一致，请重新获取" => {
            "The phone number differs from the one the code was sent to. Request a new code"
        }
        "验证码已过期，请重新发送" => "The code has expired. Send a new one",
        "请输入 6 位数字验证码" => "Enter the 6-digit verification code",

        // Schedules and send-now
        "文案不能为空" => "Message can't be empty",
        "单条文案最多 200 个字符" => "Each message must be at most 200 characters",
        "时间格式应为 HH:mm" => "Time must be in HH:mm format",
        "计划不存在" => "Schedule not found",
        "该计划还没有可发送的文案" => "This schedule has no messages to send yet",
        "今天已经发送过了" => "Already sent today",
        "发送记录不存在" => "Delivery record not found",
        "只有失败的记录可以重试" => "Only failed deliveries can be retried",

        // Friends (sparks)
        "好友不存在" => "Friend not found",
        "好友备注不能为空" => "Friend remark can't be empty",
        "好友备注最多 40 个字符" => "Friend remark must be at most 40 characters",
        "好友色调无效" => "Invalid friend tone",
        "该好友已添加守护" => "This friend is already on your list",

        // Chats and messages
        "会话 ID 太长" => "Conversation ID is too long",
        "会话短 ID 无效" => "Invalid short conversation ID",
        "会话类型无效" => "Invalid conversation type",

        // Admin console
        "管理员账号未配置" => "The administrator account is not configured",
        "请先登录管理后台" => "Please sign in to the admin console first",
        "管理员登录已过期，请重新登录" => "Your admin session has expired. Please sign in again",
        "用户名或密码不正确" => "Incorrect username or password",

        // Email channel configuration
        "验证码有效期需在 1–30 分钟之间" => "The code must be valid for 1 to 30 minutes",
        "邮件标题不能为空" => "The email subject can't be empty",
        "HTTP 接口地址格式不正确" => "Invalid HTTP endpoint URL",
        "HTTP 接口地址必须以 http:// 或 https:// 开头" => {
            "The HTTP endpoint must start with http:// or https://"
        }
        "HTTP 方法不正确" => "Invalid HTTP method",
        "请填写请求体模板" => "Fill in the request body template",
        "SMTP 服务器地址不能为空" => "The SMTP server address can't be empty",
        "发件人地址格式不正确" => "Invalid sender address",
        "收件人地址格式不正确" => "Invalid recipient address",
        "SMTP 加密方式不正确" => "Invalid SMTP encryption",
        "邮件通道只能是 http 或 smtp" => "The email channel must be http or smtp",
        "邮件通道未配置" => "The email channel is not configured",

        // Generic and routing
        "请求来源不被允许" => "This request origin is not allowed",
        "接口不存在" => "Endpoint not found",
        "服务器内部错误，请稍后再试" => "Internal server error. Please try again later",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers_with(value: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static(value));
        headers
    }

    #[test]
    fn reads_the_first_language_tag() {
        assert_eq!(locale_from_headers(&HeaderMap::new()), "zh");
        assert_eq!(locale_from_headers(&headers_with("zh-CN")), "zh");
        assert_eq!(locale_from_headers(&headers_with("en")), "en");
        assert_eq!(locale_from_headers(&headers_with("en-US,zh;q=0.8")), "en");
        assert_eq!(locale_from_headers(&headers_with("zh-CN,en;q=0.8")), "zh");
    }

    #[test]
    fn keeps_chinese_outside_an_english_request() {
        assert_eq!(localize("昵称不能为空"), "昵称不能为空");
    }

    #[tokio::test]
    async fn translates_inside_an_english_request() {
        REQUEST_LOCALE
            .scope("en", async {
                assert_eq!(localize("昵称不能为空"), "Nickname can't be empty");
                assert_eq!(
                    localize("操作过于频繁，请约 30 秒后再试"),
                    "Too many requests. Try again in about 30 seconds"
                );
                assert_eq!(
                    localize("请求邮件接口失败: timeout"),
                    "Failed to call the email API: timeout"
                );
                assert_eq!(
                    localize("登录尝试次数过多，当前已被抖音限流，暂时无法登录：访问太频繁，请稍后再试（error_code=7）"),
                    "Too many login attempts. Douyin has temporarily rate-limited sign-in: 访问太频繁，请稍后再试（error_code=7）"
                );
                // Unknown text falls back to the original message.
                assert_eq!(localize("未知错误"), "未知错误");
            })
            .await;
    }
}
