use std::borrow::Cow;

use kiri_meta::{
    loader::LoaderKind,
    modrinth::{Project, ProjectVersion, SearchResponse, loader_filters},
};
use reqwest::{Client, StatusCode};
use serde::de::DeserializeOwned;

use crate::{
    content::ContentKind,
    error::{Error, Result},
};

const DEFAULT_BASE_URL: &str = "https://api.modrinth.com/v2";

pub struct ModrinthClient<'a> {
    http: &'a Client,
    base_url: Cow<'a, str>,
}

impl<'a> ModrinthClient<'a> {
    pub fn new(http: &'a Client) -> Self {
        Self {
            http,
            base_url: Cow::Borrowed(DEFAULT_BASE_URL),
        }
    }

    pub fn with_base_url(mut self, url: impl Into<Cow<'a, str>>) -> Self {
        self.base_url = url.into();
        self
    }

    pub async fn search(
        &self,
        query: &str,
        kind: ContentKind,
        game_version: Option<&str>,
        loader: Option<LoaderKind>,
        limit: u32,
    ) -> Result<SearchResponse> {
        self.search_projects(query, kind.search_type(), game_version, loader, limit)
            .await
    }

    pub async fn search_modpacks(&self, query: &str, limit: u32) -> Result<SearchResponse> {
        self.search_projects(query, "modpack", None, None, limit)
            .await
    }

    async fn search_projects(
        &self,
        query: &str,
        project_type: &str,
        game_version: Option<&str>,
        loader: Option<LoaderKind>,
        limit: u32,
    ) -> Result<SearchResponse> {
        let mut facets = vec![vec![format!("project_type:{project_type}")]];
        if let Some(version) = game_version {
            facets.push(vec![format!("versions:{version}")]);
        }

        if let Some(kind) = loader {
            facets.push(
                loader_filters(kind)
                    .iter()
                    .map(|name| format!("categories:{name}"))
                    .collect(),
            );
        }

        let facets_json = serde_json::to_string(&facets)?;
        let limit_text = limit.to_string();
        let url = format!("{}/search", self.base_url.trim_end_matches('/'));
        let response = self
            .http
            .get(&url)
            .query(&[
                ("query", query),
                ("facets", &facets_json),
                ("limit", &limit_text),
            ])
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|source| Error::http(&url, source))?;
        response
            .json()
            .await
            .map_err(|source| Error::http(&url, source))
    }

    pub async fn project(&self, id_or_slug: &str) -> Result<Project> {
        let url = format!(
            "{}/project/{id_or_slug}",
            self.base_url.trim_end_matches('/')
        );
        self.get_json(&url, "mod", id_or_slug).await
    }

    pub async fn project_versions(
        &self,
        id_or_slug: &str,
        game_version: &str,
        loaders: &[&str],
    ) -> Result<Vec<ProjectVersion>> {
        let mut filters = vec![("game_versions", serde_json::to_string(&[game_version])?)];
        if !loaders.is_empty() {
            filters.push(("loaders", serde_json::to_string(loaders)?));
        }

        let url = format!(
            "{}/project/{id_or_slug}/version",
            self.base_url.trim_end_matches('/')
        );
        let response = self
            .http
            .get(&url)
            .query(&filters)
            .send()
            .await
            .map_err(|source| Error::http(&url, source))?;
        if response.status() == StatusCode::NOT_FOUND {
            return Err(Error::NotFound {
                what: "mod",
                name: id_or_slug.to_owned(),
            });
        }

        response
            .error_for_status()
            .map_err(|source| Error::http(&url, source))?
            .json()
            .await
            .map_err(|source| Error::http(&url, source))
    }

    pub async fn all_project_versions(&self, id_or_slug: &str) -> Result<Vec<ProjectVersion>> {
        let url = format!(
            "{}/project/{id_or_slug}/version",
            self.base_url.trim_end_matches('/')
        );
        self.get_json(&url, "modpack", id_or_slug).await
    }

    pub async fn version(&self, version_id: &str) -> Result<ProjectVersion> {
        let url = format!(
            "{}/version/{version_id}",
            self.base_url.trim_end_matches('/')
        );
        self.get_json(&url, "mod version", version_id).await
    }

    pub async fn version_by_hash(&self, sha1: &str) -> Result<Option<ProjectVersion>> {
        let url = format!(
            "{}/version_file/{sha1}?algorithm=sha1",
            self.base_url.trim_end_matches('/')
        );
        match self.get_json(&url, "file", sha1).await {
            Ok(version) => Ok(Some(version)),
            Err(Error::NotFound { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        url: &str,
        what: &'static str,
        name: &str,
    ) -> Result<T> {
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|source| Error::http(url, source))?;
        if response.status() == StatusCode::NOT_FOUND {
            return Err(Error::NotFound {
                what,
                name: name.to_owned(),
            });
        }

        response
            .error_for_status()
            .map_err(|source| Error::http(url, source))?
            .json()
            .await
            .map_err(|source| Error::http(url, source))
    }
}
