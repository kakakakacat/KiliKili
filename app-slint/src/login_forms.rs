//! 密码、短信与风控表单的宿主编排（#410）。服务端分支由 bili-api 判定，
//! 本模块只投递任务、显示弹窗；世代号使离页或取消后的结果不能再登录。
use std::cell::RefCell;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bili_api::defaults::login_context;
use bili_api::http::TransportConfig;
use bili_api::login::{self, SmsLoginInput};
use bili_api::transport_reqwest::ReqwestTransport;
use bili_domain::error::DomainError;
use bili_domain::login::{
    CaptchaRegistration, CaptchaSolution, PasswordLogin, RiskVerification, SmsReceipt, SmsSent,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio::runtime::Handle;

use crate::session::Session;
use crate::{AppWindow, Login};

struct State {
    window: Weak<AppWindow>,
    rt: Handle,
    session: Arc<Session>,
    generation: u64,
    receipt: Option<SmsReceipt>,
    risk: Option<RiskVerification>,
    risk_key: String,
    cooldown: slint::Timer,
}
crate::ui_local::ui_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}
fn state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with_borrow_mut(|s| s.as_mut().map(f))
}
fn window() -> Option<AppWindow> {
    state(|s| s.window.upgrade()).flatten()
}
fn current(generation: u64) -> bool {
    state(|s| s.generation == generation) == Some(true)
}
fn transport() -> ReqwestTransport {
    ReqwestTransport::new(TransportConfig::default())
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn message(text: &str) {
    if let Some(app) = window() {
        crate::toast::show(&app, text, false);
    }
}
fn idle() {
    if let Some(app) = window() {
        app.global::<Login>().set_form_busy(false);
    }
}
fn start() -> Option<u64> {
    let app = window()?;
    if app.global::<Login>().get_form_busy() {
        return None;
    }
    app.global::<Login>().set_form_busy(true);
    state(|s| {
        s.generation += 1;
        s.generation
    })
}
fn env() -> Option<login::LoginEnv> {
    state(|s| crate::login::login_env(&s.session))
}

/// 所有异步边界统一检查世代，避免切换标签后串入上一条登录流程。
fn run<T: Send + 'static>(
    generation: u64,
    future: impl Future<Output = Result<T, DomainError>> + Send + 'static,
    done: impl FnOnce(T) + Send + 'static,
) {
    let Some(rt) = state(|s| s.rt.clone()) else {
        return;
    };
    rt.spawn(async move {
        let result = future.await;
        let _ = slint::invoke_from_event_loop(move || {
            if !current(generation) {
                return;
            }
            match result {
                Ok(value) => done(value),
                Err(error) => {
                    // 只记错误本身；手机号、密码、验证码与各类 key 一律不进日志。
                    eprintln!("[login] 请求失败：{}", error.detail());
                    idle();
                    message(error.detail());
                }
            }
        });
    });
}

pub fn install(app: &AppWindow, rt: Handle, session: Arc<Session>) {
    let ui = app.global::<Login>();
    let prefixes: Vec<SharedString> = bili_domain::dial_prefix::dial_prefixes()
        .into_iter()
        .map(|row| format!("{} +{}", row.cname, row.country_id).into())
        .collect();
    ui.set_dial_prefixes(ModelRc::new(VecModel::from(prefixes)));
    // 登录面板的区号胶囊只显示「+86」（#702）。
    let codes: Vec<SharedString> = bili_domain::dial_prefix::dial_prefixes()
        .into_iter()
        .map(|row| format!("+{}", row.country_id).into())
        .collect();
    ui.set_dial_codes(ModelRc::new(VecModel::from(codes)));
    ui.on_forgot_password(|| {
        if let Err(error) = webbrowser::open("https://passport.bilibili.com/passport/findPassword")
        {
            message(&format!("打开浏览器失败：{error}"));
        }
    });
    ui.on_password_login(|username, password| {
        if username.is_empty() || password.is_empty() {
            message("用户名或密码不能为空");
            return;
        }
        if let Some(generation) = start() {
            password_login(
                generation,
                username.to_string(),
                password.to_string(),
                CaptchaSolution::default(),
            );
        }
    });
    ui.on_sms_send(|index, tel| {
        if tel.is_empty() {
            message("手机号不能为空");
            return;
        }
        if state(|s| s.receipt.as_ref().is_some_and(|r| r.cooldown(now_ms()) > 0)) == Some(true) {
            return;
        }
        let Some(cid) = country(index) else { return };
        if let Some(generation) = start() {
            send_sms(generation, cid, tel.to_string(), CaptchaSolution::default());
        }
    });
    ui.on_sms_login(|index, tel, code| {
        let Some(cid) = country(index) else { return };
        if tel.is_empty() {
            message("手机号不能为空");
            return;
        }
        let receipt = state(|s| s.receipt.clone()).flatten();
        let Some(receipt) = receipt.filter(|r| r.matches(&cid, tel.as_str())) else {
            message("请先为当前手机号获取验证码");
            return;
        };
        if code.is_empty() {
            message("验证码不能为空");
            return;
        }
        if receipt.expired(now_ms()) {
            message("验证码已过期，请重新获取");
            return;
        }
        let Some(generation) = start() else { return };
        let Some(env) = env() else { return };
        let input = SmsLoginInput {
            cid,
            tel: tel.to_string(),
            code: code.to_string(),
            captcha_key: receipt.captcha_key,
        };
        run(
            generation,
            async move {
                login::login_by_sms(
                    &transport(),
                    &login_context(),
                    &env,
                    &mut bili_protocol::risk::SystemEntropy,
                    &input,
                )
                .await
            },
            |tokens| {
                idle();
                crate::login::finish_login(tokens);
            },
        );
    });
    ui.on_risk_send(risk_send);
    ui.on_risk_submit(|code| risk_submit(code.to_string()));
    ui.on_risk_cancel(cancel);
    STATE.set(Some(State {
        window: app.as_weak(),
        rt,
        session,
        generation: 0,
        receipt: None,
        risk: None,
        risk_key: String::new(),
        cooldown: slint::Timer::default(),
    }));
}
fn country(index: i32) -> Option<String> {
    bili_domain::dial_prefix::dial_prefixes()
        .get(usize::try_from(index).ok()?)
        .map(|r| r.country_id.to_string())
}

pub fn cancel() {
    state(|s| {
        s.generation += 1;
        s.risk = None;
        s.risk_key.clear();
    });
    crate::geetest::cancel();
    if let Some(app) = window() {
        let ui = app.global::<Login>();
        ui.set_form_busy(false);
        ui.set_risk_open(false);
        ui.set_password("".into());
        ui.set_risk_code("".into());
    }
}

/// 对应 Flutter 控制器销毁；临时短信凭证不能带进下一次登录页会话。
pub fn leave() {
    cancel();
    state(|s| {
        s.receipt = None;
        s.cooldown.stop();
    });
    if let Some(app) = window() {
        let ui = app.global::<Login>();
        ui.set_sms_cooldown(0);
        ui.set_sms_code("".into());
        ui.set_username("".into());
        ui.set_tel("".into());
        ui.set_dial_index(0);
    }
}

fn password_login(generation: u64, username: String, password: String, solution: CaptchaSolution) {
    let Some(env) = env() else { return };
    run(
        generation,
        async move {
            let result = login::login_by_password(
                &transport(),
                &login_context(),
                &env,
                &mut bili_protocol::risk::SystemEntropy,
                &username,
                &password,
                &solution,
            )
            .await?;
            Ok((result, username, password))
        },
        move |(result, username, password)| match result {
            PasswordLogin::Authenticated(tokens) => {
                idle();
                crate::login::finish_login(*tokens);
            }
            PasswordLogin::CaptchaRequired(registration) => {
                // 密码接口的注册不能换成 preCapture，必须与本次登录挑战保持一致。
                // 捕获本次提交的输入，避免过完验证后混用用户后来改过的账号或密码。
                captcha(generation, *registration, false, move |solution| {
                    password_login(generation, username, password, solution)
                });
            }
            PasswordLogin::RiskControl(risk) => {
                message(&risk.message);
                let tmp_code = risk.tmp_code.clone();
                run(
                    generation,
                    async move {
                        login::fetch_safe_center_info(&transport(), &login_context(), &tmp_code)
                            .await
                    },
                    move |info| {
                        idle();
                        if !info.tel_verify {
                            message("当前账号未支持手机号验证，请尝试其它登录方式");
                            return;
                        }
                        state(|s| {
                            s.risk = Some(*risk);
                            s.risk_key.clear();
                        });
                        if let Some(app) = window() {
                            app.global::<Login>().set_risk_tel(
                                info.hide_tel
                                    .unwrap_or_else(|| "未能获取手机号".into())
                                    .into(),
                            );
                            app.global::<Login>().set_risk_code("".into());
                            app.global::<Login>().set_risk_open(true);
                        }
                    },
                );
            }
        },
    );
}

fn captcha(
    generation: u64,
    registration: CaptchaRegistration,
    refresh: bool,
    done: impl FnOnce(CaptchaSolution) + Send + 'static,
) {
    run(
        generation,
        async move {
            if !refresh {
                return Ok(registration);
            }
            let mut geetest = login_context();
            geetest.base_url = login::path::GEETEST_BASE_URL.into();
            // 第三方极验主机不得带 bilibili 凭据。
            geetest.cookie = None;
            geetest.csrf = None;
            login::resolve_captcha(
                &transport(),
                &geetest,
                &login_context(),
                registration,
                false,
            )
            .await
        },
        move |registration| {
            let Some(app) = window() else { return };
            let result = crate::geetest::open(&app, registration, move |solution| {
                if !current(generation) {
                    return;
                }
                match solution {
                    Some(solution) => done(solution),
                    None => idle(),
                }
            });
            if let Err(error) = result {
                idle();
                message(&error);
            }
        },
    );
}

fn send_sms(generation: u64, cid: String, tel: String, solution: CaptchaSolution) {
    let Some(env) = env() else { return };
    let solved = solution.validate.is_some();
    run(
        generation,
        async move {
            let result =
                login::send_sms_code(&transport(), &login_context(), &env, &cid, &tel, &solution)
                    .await?;
            Ok((result, cid, tel))
        },
        move |(result, cid, tel)| match result {
            SmsSent::Sent { captcha_key } => {
                // 「服务端已受理」与「真的收到短信」是两回事；收不到时先凭这行
                // 判断请求有没有成功（#448 真机排查）。
                eprintln!("[login] 短信发送：服务端已受理（区号 {cid}，带人机验证结果 {solved}）");
                state(|s| {
                    s.receipt = Some(SmsReceipt {
                        cid,
                        tel,
                        captcha_key,
                        sent_at_ms: now_ms(),
                    });
                    s.cooldown.start(
                        slint::TimerMode::Repeated,
                        Duration::from_secs(1),
                        cooldown_tick,
                    );
                });
                cooldown_tick();
                idle();
                message("短信验证码已发送，请查收");
                if let Some(app) = window() {
                    let ui = app.global::<Login>();
                    ui.set_sms_focus_token(ui.get_sms_focus_token().wrapping_add(1));
                }
            }
            SmsSent::CaptchaRequired(registration) => {
                eprintln!("[login] 短信发送：服务端要求人机验证");
                captcha(generation, *registration, true, move |solution| {
                    send_sms(generation, cid, tel, solution)
                })
            }
        },
    );
}
fn cooldown_tick() {
    state(|s| {
        let left = s.receipt.as_ref().map_or(0, |r| r.cooldown(now_ms()));
        if left == 0 {
            s.cooldown.stop();
        }
        if let Some(app) = s.window.upgrade() {
            app.global::<Login>().set_sms_cooldown(left as i32);
        }
    });
}

fn risk_send() {
    let Some(risk) = state(|s| s.risk.clone()).flatten() else {
        return;
    };
    let Some(generation) = start() else { return };
    run(
        generation,
        async { login::pre_capture(&transport(), &login_context()).await },
        move |registration| {
            captcha(generation, registration, true, move |solution| {
                let Some(env) = env() else { return };
                run(
                    generation,
                    async move {
                        login::send_safe_center_sms(
                            &transport(),
                            &login_context(),
                            &env,
                            &risk,
                            None,
                            &solution,
                        )
                        .await
                    },
                    |key| {
                        state(|s| s.risk_key = key);
                        idle();
                        message("短信验证码已发送，请查收");
                    },
                );
            });
        },
    );
}
fn risk_submit(code: String) {
    if code.is_empty() {
        message("请输入短信验证码");
        return;
    }
    let Some((risk, key)) = state(|s| s.risk.clone().map(|r| (r, s.risk_key.clone()))).flatten()
    else {
        return;
    };
    if key.is_empty() {
        message("请先发送短信验证码");
        return;
    }
    let Some(generation) = start() else { return };
    let Some(env) = env() else { return };
    run(
        generation,
        async move {
            let transport = transport();
            let ctx = login_context();
            let oauth =
                login::verify_safe_center_sms(&transport, &ctx, &env, &risk, &code, &key, None)
                    .await?;
            login::exchange_oauth_code(&transport, &ctx, &env, &oauth).await
        },
        |tokens| {
            idle();
            crate::login::finish_login(tokens);
        },
    );
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn switching_to_qr_cancels_pending_form_and_clears_sensitive_inputs() {
        i_slint_backend_testing::init_no_event_loop();
        let app = AppWindow::new().unwrap();
        // 不驱动这个运行时，切到扫码时排入的 HTTP 任务不会访问网络。
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let credentials = Arc::new(crate::credentials::CredentialStore::in_memory());
        let session = Arc::new(Session::new(credentials));
        crate::login::install(
            &app,
            rt.handle().clone(),
            crate::covers::Covers::in_memory(),
            session,
        );
        let ui = app.global::<Login>();
        state(|s| {
            s.receipt = Some(SmsReceipt {
                cid: "86".into(),
                tel: "13800000000".into(),
                captcha_key: "temporary-key".into(),
                sent_at_ms: now_ms(),
            })
        });
        ui.set_sms_cooldown(60);
        ui.set_sms_code("123456".into());
        for target in [0, 1, 3] {
            ui.set_tab(2);
            ui.set_password("test-only-password".into());
            ui.set_risk_code("123456".into());
            ui.set_risk_open(true);
            let generation = start().unwrap();
            assert!(start().is_none(), "提交期间不能再开第二条登录请求");
            ui.invoke_select_tab(target);
            assert!(!current(generation), "旧请求不能在切换后继续消费结果");
            assert_eq!(ui.get_tab(), target);
            assert!(!ui.get_form_busy());
            assert!(!ui.get_risk_open());
            assert!(ui.get_password().is_empty());
            assert!(ui.get_risk_code().is_empty());
            assert!(state(|s| s.receipt.is_some()).unwrap());
            assert_eq!(ui.get_sms_cooldown(), 60);
        }
        crate::login::leave();
        assert!(state(|s| s.receipt.is_none()).unwrap());
        assert_eq!(ui.get_sms_cooldown(), 0);
        assert!(ui.get_sms_code().is_empty());
    }
}
