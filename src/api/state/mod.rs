use super::*;

impl super::AppState {
    pub async fn open_auto_open_projects(&self) {
        let rows = match sqlx::query(
            "SELECT project_id FROM projects WHERE json_extract(project_json, '$.auto_open') = 1 ORDER BY project_id",
        )
        .fetch_all(self.store.pool())
        .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::error!(%error, "could not load projects configured to open at startup");
                return;
            }
        };
        for row in rows {
            let id: String = row.get("project_id");
            let Ok(id) = Uuid::parse_str(&id) else {
                tracing::warn!(project_id = %id, "skipping project with invalid ID during startup open");
                continue;
            };
            if let Err(error) = super::projects::open_project_lifecycle(self.clone(), id).await {
                tracing::error!(project_id = %id, error = %error.message, "could not open project configured for startup");
            }
        }
    }

    pub fn new(store: Store) -> Self {
        Self {
            store,
            runtime: DockerRuntime::new(),
            qemu: QemuRuntime::new(),
            vpcs: VpcsRuntime::new(),
            dynamips: DynamipsRuntime::new(),
            builtin: BuiltinRuntime::default(),
            host_interface_validation: HostInterfaceValidation::default(),
            ubridge: UbridgeRuntime::new(),
            marketplace: MarketplaceCatalog::new(),
            bind_address: std::env::var("NETWORK_SIMULATOR_BIND")
                .ok()
                .and_then(|address| address.parse().ok())
                .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 3080))),
            started_at: Instant::now(),
            project_operation_locks: Arc::new(StdMutex::new(HashMap::new())),
            project_deletion_locks: Arc::new(StdMutex::new(HashMap::new())),
            node_operation_locks: Arc::new(StdMutex::new(HashMap::new())),
            mirror_project_locks: Arc::new(StdMutex::new(HashMap::new())),
            project_activity: ProjectActivityTracker::default(),
            idle_stop_minutes: configured_idle_stop_minutes(),
            auto_close_delay: configured_auto_close_delay(),
            web_wireshark: Arc::new(crate::web_wireshark::WebWiresharkManager::default()),
            web_sessions: Default::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_runtimes(
        store: Store,
        runtime: DockerRuntime,
        qemu: QemuRuntime,
        vpcs: VpcsRuntime,
        dynamips: DynamipsRuntime,
        marketplace: MarketplaceCatalog,
    ) -> Self {
        Self::with_runtimes_and_ubridge(
            store,
            runtime,
            qemu,
            vpcs,
            dynamips,
            UbridgeRuntime::new(),
            marketplace,
        )
    }

    #[cfg(test)]
    pub(super) fn with_runtimes_and_ubridge(
        store: Store,
        runtime: DockerRuntime,
        qemu: QemuRuntime,
        vpcs: VpcsRuntime,
        dynamips: DynamipsRuntime,
        ubridge: UbridgeRuntime,
        marketplace: MarketplaceCatalog,
    ) -> Self {
        Self {
            store,
            runtime,
            qemu,
            vpcs,
            dynamips,
            builtin: BuiltinRuntime::default(),
            host_interface_validation: HostInterfaceValidation::default(),
            ubridge,
            marketplace,
            bind_address: SocketAddr::from(([127, 0, 0, 1], 3080)),
            started_at: Instant::now(),
            project_operation_locks: Arc::new(StdMutex::new(HashMap::new())),
            project_deletion_locks: Arc::new(StdMutex::new(HashMap::new())),
            node_operation_locks: Arc::new(StdMutex::new(HashMap::new())),
            mirror_project_locks: Arc::new(StdMutex::new(HashMap::new())),
            project_activity: ProjectActivityTracker::default(),
            idle_stop_minutes: configured_idle_stop_minutes(),
            auto_close_delay: configured_auto_close_delay(),
            web_wireshark: Arc::new(crate::web_wireshark::WebWiresharkManager::default()),
            web_sessions: Default::default(),
        }
    }

    pub fn with_bind_address(mut self, bind_address: SocketAddr) -> Self {
        self.bind_address = bind_address;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_host_interface_validation(
        mut self,
        host_interface_validation: HostInterfaceValidation,
    ) -> Self {
        self.host_interface_validation = host_interface_validation;
        self
    }

    pub(super) fn validate_host_interfaces(&self, node: &Value) -> Result<(), String> {
        // A remote Cloud/NAT node maps interfaces on its own host; that host's
        // create/update routes validate existence and protection against its own
        // policy. Applying controller-host facts here rejects valid remote-only
        // interfaces and can enforce the wrong machine's protected set.
        if super::remote_compute::is_remote(node).is_some() {
            return Ok(());
        }
        self.host_interface_validation.validate(node)
    }

    pub(super) async fn auto_close_after_disconnect(&self, project_id: &str) {
        sleep(self.auto_close_delay).await;
        if self.project_activity.has_open_websockets(project_id) {
            return;
        }
        let project = match fetch_project(self.store.pool(), project_id).await {
            Ok(project) => project,
            Err(error) => {
                tracing::debug!(error = %error.message, %project_id, "project disappeared before auto-close");
                return;
            }
        };
        if !project["auto_close"].as_bool().unwrap_or(false)
            || project["status"].as_str() != Some("opened")
        {
            return;
        }
        let Ok(project_uuid) = Uuid::parse_str(project_id) else {
            return;
        };
        if let Err(error) = projects::set_project_status(self.clone(), project_uuid, "closed").await
        {
            tracing::error!(error = %error.message, %project_id, "could not auto-close project after notifications disconnected");
        }
    }

    pub(super) async fn lock_project_operations(&self, project_id: &str) -> OwnedMutexGuard<()> {
        let lock = self
            .project_operation_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(project_id.to_owned())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone();
        lock.lock_owned().await
    }

    pub(super) async fn lock_project_deletions(&self, project_id: &str) -> OwnedMutexGuard<()> {
        let lock = self
            .project_deletion_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(project_id.to_owned())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone();
        lock.lock_owned().await
    }

    pub(super) async fn lock_node_operations(
        &self,
        project_id: &str,
        node_id: &str,
    ) -> OwnedMutexGuard<()> {
        let lock = self
            .node_operation_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry((project_id.to_owned(), node_id.to_owned()))
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone();
        lock.lock_owned().await
    }

    /// Serializes remote mirror-project creation, node creation and rollback
    /// cleanup for one project and compute. A request that created a fresh
    /// mirror project must not delete it while a sibling request is creating a
    /// node in that same project, and a sibling must not create into a mirror
    /// project that is about to be rolled back.
    pub(super) async fn lock_mirror_project_operations(
        &self,
        project_id: &str,
        compute_id: &str,
    ) -> OwnedMutexGuard<()> {
        let lock = self
            .mirror_project_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry((project_id.to_owned(), compute_id.to_owned()))
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone();
        lock.lock_owned().await
    }

}

mod lifecycle;
mod recovery;
pub(crate) use recovery::*;
