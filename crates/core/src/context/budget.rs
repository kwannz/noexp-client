use kernel::{AppError, AppResult, ModelSpec};

/// The model's context window, or an explicit error when NOEXP publishes none: a run is never
/// budgeted or compacted against a guessed window.
pub fn model_context_window(model: &ModelSpec) -> AppResult<u32> {
    match model.context_window {
        Some(window) if window > 0 => Ok(window),
        Some(_) | None => Err(AppError::Gateway(format!(
            "NOEXP publishes no context window for {}, so this conversation cannot be budgeted",
            model.id
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::model_context_window;
    use kernel::{published_context_window, ModelSpec};

    #[test]
    fn only_a_published_window_budgets_a_run() {
        let spec = |id: &str| ModelSpec {
            id: id.into(),
            name: id.into(),
            provider: String::new(),
            context_window: published_context_window(id),
            is_estimated: published_context_window(id).is_none(),
            supported_efforts: Vec::new(),
        };
        let terra = spec(kernel::DEFAULT_MODEL_ID);
        assert_eq!(
            model_context_window(&terra).expect("Terra's published window"),
            1_050_000
        );
        let other = spec("other-model");
        let error = model_context_window(&other).expect_err("no guessed window");
        assert!(error.to_string().contains("other-model"), "{error}");
    }
}
