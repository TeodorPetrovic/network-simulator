//! Thin client for the controller `/v3` API.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    pub base: String,
    token: Arc<Mutex<Option<String>>>,
}

#[derive(Debug)]
pub enum ApiError {
    Unreachable(String),
    Unauthorized,
    Status(u16, String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Unreachable(error) => write!(f, "unreachable: {error}"),
            ApiError::Unauthorized => write!(f, "authentication required"),
            ApiError::Status(code, text) => write!(f, "HTTP {code}: {text}"),
        }
    }
}

impl Api {
    pub fn new(base: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(3))
            .danger_accept_invalid_certs(true)
            .build()
            .expect("http client");
        Self { http, base: base.trim_end_matches('/').to_owned(), token: Arc::default() }
    }

    pub fn has_token(&self) -> bool {
        self.token.lock().unwrap().is_some()
    }

    pub async fn login(&self, user: &str, password: &str) -> Result<(), ApiError> {
        let response = self
            .http
            .post(format!("{}/v3/access/users/authenticate", self.base))
            .json(&json!({"username": user, "password": password}))
            .send()
            .await
            .map_err(|error| ApiError::Unreachable(error.to_string()))?;
        if !response.status().is_success() {
            return Err(ApiError::Status(response.status().as_u16(), "login rejected".to_owned()));
        }
        let body: Value = response.json().await.map_err(|error| ApiError::Unreachable(error.to_string()))?;
        let token = body["access_token"].as_str().ok_or(ApiError::Unauthorized)?.to_owned();
        *self.token.lock().unwrap() = Some(token);
        Ok(())
    }

    pub async fn request(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, ApiError> {
        let mut request = self.http.request(method, format!("{}{path}", self.base));
        if let Some(token) = self.token.lock().unwrap().clone() {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|error| ApiError::Unreachable(error.to_string()))?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            *self.token.lock().unwrap() = None;
            return Err(ApiError::Unauthorized);
        }
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| value["message"].as_str().map(str::to_owned))
                .unwrap_or(text);
            return Err(ApiError::Status(status.as_u16(), detail));
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub async fn get(&self, path: &str) -> Result<Value, ApiError> {
        self.request(Method::GET, path, None).await
    }
}
