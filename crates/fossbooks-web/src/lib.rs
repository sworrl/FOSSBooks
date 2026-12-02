#[cfg(target_arch = "wasm32")]
mod web_app {
    use eframe::wasm_bindgen::JsCast;
    use fossbooks_proto::{ClientTransportKind, RpcEnvelope, RpcRequest, RpcResponse};
    use fossbooks_ui::{BackendBridge, FossBooksApp};
    use std::cell::RefCell;
    use std::rc::Rc;
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{Headers, Request, RequestInit, RequestMode, Response};

    struct WebHttpBridge {
        queue: Rc<RefCell<Vec<RpcResponse>>>,
        seq: u64,
        session_id: String,
        repaint_ctx: Rc<RefCell<Option<egui::Context>>>,
    }

    impl WebHttpBridge {
        fn new() -> Self {
            Self {
                queue: Rc::new(RefCell::new(Vec::new())),
                seq: 0,
                session_id: format!("web-{}", js_sys::Math::random()),
                repaint_ctx: Rc::new(RefCell::new(None)),
            }
        }
    }

    impl BackendBridge for WebHttpBridge {
        fn transport_kind(&self) -> ClientTransportKind {
            ClientTransportKind::WebHttp
        }

        fn set_repaint_ctx(&mut self, ctx: egui::Context) {
            *self.repaint_ctx.borrow_mut() = Some(ctx);
        }

        fn send(&mut self, req: RpcRequest) {
            self.seq += 1;
            let env = RpcEnvelope {
                request_id: self.seq,
                actor: "web-user".into(),
                session_id: self.session_id.clone(),
                auth: None,
                payload: req,
            };
            let Ok(body) = serde_json::to_string(&env) else {
                return;
            };
            let queue = self.queue.clone();
            let repaint_ctx = self.repaint_ctx.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let opts = RequestInit::new();
                opts.set_method("POST");
                opts.set_mode(RequestMode::SameOrigin);
                opts.set_body(&JsValue::from_str(&body));
                if let Ok(hdrs) = Headers::new() {
                    let _ = hdrs.set("Content-Type", "application/json");
                    opts.set_headers(&hdrs);
                }
                let Ok(request) = Request::new_with_str_and_init("/api/rpc", &opts) else {
                    return;
                };
                let Some(win) = web_sys::window() else {
                    return;
                };
                let Ok(resp_val) = JsFuture::from(win.fetch_with_request(&request)).await else {
                    return;
                };
                let Ok(resp) = resp_val.dyn_into::<Response>() else {
                    return;
                };
                let Ok(text_promise) = resp.text() else {
                    return;
                };
                let Ok(text_js) = JsFuture::from(text_promise).await else {
                    return;
                };
                if let Some(txt) = text_js.as_string() {
                    if let Ok(parsed) = serde_json::from_str::<RpcResponse>(&txt) {
                        queue.borrow_mut().push(parsed);
                        if let Some(ctx) = repaint_ctx.borrow().as_ref() {
                            ctx.request_repaint();
                        }
                    }
                }
            });
        }

        fn poll(&mut self) -> Vec<RpcResponse> {
            std::mem::take(&mut *self.queue.borrow_mut())
        }
    }

    #[wasm_bindgen(start)]
    pub fn start() -> Result<(), JsValue> {
        let win = web_sys::window().ok_or("no window")?;
        let doc = win.document().ok_or("no document")?;
        let canvas = doc
            .get_element_by_id("fossbooks_canvas")
            .ok_or("missing #fossbooks_canvas")?
            .dyn_into::<web_sys::HtmlCanvasElement>()?;

        wasm_bindgen_futures::spawn_local(async move {
            let runner = eframe::WebRunner::new();
            let web_options = eframe::WebOptions::default();
            let _ = runner
                .start(
                    canvas,
                    web_options,
                    Box::new(|_cc| Ok(Box::new(FossBooksApp::new(Box::new(WebHttpBridge::new()), None)))),
                )
                .await;
        });
        Ok(())
    }
}
