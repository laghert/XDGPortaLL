//! Szkielet interfejsu D-Bus `org.freedesktop.impl.portal.ScreenCast`
//! podłączony do okna wyboru w stylu Calcite.
//!
//! Uwaga: pełne strumieniowanie PipeWire wymaga jeszcze podpięcia node ID z kompozytora
//! (`llwm` / `ext-image-copy-capture` lub `wlr-screencopy`).

use {
    super::gui::{ScreenCastUi, SourceKind},
    crate::{
        core::{request::run_request, response::Response, session_manager::SessionManager},
        gui::UiProxy,
    },
    std::{collections::HashMap, sync::Mutex},
    zbus::{ObjectServer, OwnedObjectPath, OwnedVariant, SerializeDict, Type, fdo, interface, message::Header},
};

#[derive(Default)]
struct SessionOptions {
    source_types: u32,
    multiple: bool,
    cursor_mode: u32,
    persist_mode: u32,
}

#[derive(SerializeDict, Type, Debug, Default)]
#[zbus(signature = "dict")]
struct SelectSourcesResults {}

#[derive(SerializeDict, Type, Debug, Default)]
#[zbus(signature = "dict")]
struct StartResults {
    streams: Vec<(u32, HashMap<String, OwnedVariant>)>,
    persist_mode: u32,
}

pub struct ScreenCast {
    proxy: UiProxy,
    session_manager: SessionManager,
    sessions: Mutex<HashMap<String, SessionOptions>>,
}

impl ScreenCast {
    pub fn new(proxy: &UiProxy, session_manager: SessionManager) -> Self {
        Self {
            proxy: proxy.clone(),
            session_manager,
            sessions: Mutex::new(HashMap::new()),
        }
    }
}

#[interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl ScreenCast {
    #[zbus(property)]
    fn version(&self) -> u32 {
        4
    }

    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        // 1 = monitor, 2 = okno
        3
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        // 1 = ukryty, 2 = wbudowany
        3
    }

    async fn create_session(
        &self,
        handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        app_id: String,
        _options: HashMap<String, OwnedVariant>,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<Response<HashMap<String, OwnedVariant>>> {
        let sender = header
            .sender()
            .ok_or_else(|| fdo::Error::Failed("No sender in message header".to_owned()))?;
        Ok(run_request(
            server,
            self.session_manager.clone(),
            &app_id,
            sender.as_str(),
            handle,
            async {
                self.sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(session_handle.to_string(), SessionOptions::default());
                Response::success(HashMap::new())
            },
        )
        .await)
    }

    async fn select_sources(
        &self,
        handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        app_id: String,
        options: HashMap<String, OwnedVariant>,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<Response<SelectSourcesResults>> {
        let sender = header
            .sender()
            .ok_or_else(|| fdo::Error::Failed("No sender in message header".to_owned()))?;
        Ok(run_request(
            server,
            self.session_manager.clone(),
            &app_id,
            sender.as_str(),
            handle,
            async {
                let mut opts = SessionOptions::default();
                if let Some(v) = options.get("types")
                    && let Ok(t) = u32::try_from(&**v)
                {
                    opts.source_types = t;
                }
                if let Some(v) = options.get("multiple")
                    && let Ok(m) = bool::try_from(&**v)
                {
                    opts.multiple = m;
                }
                if let Some(v) = options.get("cursor_mode")
                    && let Ok(c) = u32::try_from(&**v)
                {
                    opts.cursor_mode = c;
                }
                if let Some(v) = options.get("persist_mode")
                    && let Ok(p) = u32::try_from(&**v)
                {
                    opts.persist_mode = p;
                }
                self.sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(session_handle.to_string(), opts);
                Response::success(SelectSourcesResults::default())
            },
        )
        .await)
    }

    async fn start(
        &self,
        handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        options: HashMap<String, OwnedVariant>,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<Response<StartResults>> {
        let sender = header
            .sender()
            .ok_or_else(|| fdo::Error::Failed("No sender in message header".to_owned()))?;
        Ok(run_request(
            server,
            self.session_manager.clone(),
            &app_id,
            sender.as_str(),
            handle,
            async {
                let (source_types, multiple, allow_cursor_toggle, allow_persist) = {
                    let guard = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
                    guard
                        .get(&session_handle.to_string())
                        .map(|o| (o.source_types, o.multiple, o.cursor_mode != 1, o.persist_mode > 0))
                        .unwrap_or((3, false, true, false))
                };
                let activation_token = options
                    .get("activation_token")
                    .and_then(|v| <&str>::try_from(&**v).ok())
                    .map(str::to_owned);

                let ui = ScreenCastUi {
                    app_id: app_id.clone(),
                    parent_window,
                    activation_token,
                    source_types,
                    multiple,
                    allow_cursor_toggle,
                    allow_persist,
                };

                match ui.run(&self.proxy).await {
                    Ok(res) => {
                        tracing::info!(
                            count = res.selected.len(),
                            show_cursor = res.show_cursor,
                            persist = res.persist,
                            "ScreenCast: użytkownik wybrał źródła (oczekuje na node ID PipeWire z kompozytora)"
                        );
                        let streams = res
                            .selected
                            .into_iter()
                            .map(|s| {
                                let mut props = HashMap::new();
                                let source_type: u32 = match s.kind {
                                    SourceKind::Monitor => 1,
                                    SourceKind::Window => 2,
                                };
                                props.insert("source_type".to_owned(), OwnedVariant::from(source_type));
                                // Node ID 0 sygnalizuje brak aktywnego strumienia PipeWire dopóki kompozytor go nie dostarczy.
                                (0u32, props)
                            })
                            .collect();
                        Response::success(StartResults {
                            streams,
                            persist_mode: if res.persist { 2 } else { 0 },
                        })
                    }
                    Err(_) => Response::cancelled(),
                }
            },
        )
        .await)
    }
}
