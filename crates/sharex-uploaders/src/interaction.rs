//! User interaction hooks used while routing or uploading (for example the per-upload destination picker).

/// One destination instance offered by the per-upload picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstancePickerOption {
    pub id: String,
    pub name: String,
    pub uploader: String,
}

/// What the picker shows when a routed instance cannot take an upload (R008 §3.3, §3.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstancePickerPrompt {
    pub file_name: String,
    /// The route that matched (`Videos`, `PNG`, ...).
    pub route_label: String,
    /// The instance the route points to.
    pub target_name: String,
    /// Why it cannot be used: missing, removed or invalid settings.
    pub reason: String,
    /// Instances that accept the file and are configured, for this one upload.
    pub compatible_instances: Vec<InstancePickerOption>,
}

/// Asks the user something while uploading or resolving a route.
pub trait Interaction: Send + Sync {
    fn input_box(&self, _title: &str, default: &str) -> Option<String> {
        Some(default.to_string())
    }

    fn select(&self, values: &[String]) -> Option<String> {
        values.first().cloned()
    }

    fn output_box(&self, _title: &str, _text: &str) {}

    /// The per-upload picker: returns the id of the instance chosen for this one upload (the route is not
    /// changed), or `None` when cancelled or when no UI is available.
    fn pick_instance(&self, _prompt: &InstancePickerPrompt) -> Option<String> {
        None
    }
}

/// No user interaction: input boxes return their default text and selections the first value.
pub struct NoInteraction;

impl Interaction for NoInteraction {}
