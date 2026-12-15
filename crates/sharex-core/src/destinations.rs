//! Upload destinations (`ShareX.UploadersLib/Enums.cs`): enum names as stored in the task settings, with their
//! display names (`[Description]`, or localized for the `// Localized` ones).

/// A destination enum: its C# type name and its values with fixed display names (`None` = localized).
pub struct DestinationList {
    pub type_name: &'static str,
    pub values: &'static [(&'static str, Option<&'static str>)],
}

impl DestinationList {
    /// The display name of `value` (`GetLocalizedDescription`).
    pub fn describe(&self, value: &str) -> &'static str {
        let (name, fallback) = match self
            .values
            .iter()
            .find(|(n, _)| *n == value)
            .or(self.values.first())
        {
            Some((n, d)) => (*n, d.unwrap_or(n)),
            None => return "",
        };
        sharex_l10n::tr_name(
            sharex_l10n::uploaders::CATALOG,
            &format!("{}_{name}", self.type_name),
        )
        .unwrap_or(fallback)
    }

    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.values.iter().map(|(n, _)| *n)
    }
}

pub const IMAGE_DESTINATIONS: DestinationList = DestinationList {
    type_name: "ImageDestination",
    values: &[("FileUploader", None)],
};

pub const TEXT_DESTINATIONS: DestinationList = DestinationList {
    type_name: "TextDestination",
    values: &[("FileUploader", None)],
};

pub const FILE_DESTINATIONS: DestinationList = DestinationList {
    type_name: "FileDestination",
    values: &[
        ("AmazonS3", Some("Amazon S3")),
        ("ImgFish", Some("img.fish")),
    ],
};

pub const URL_SHORTENERS: DestinationList = DestinationList {
    type_name: "UrlShortenerType",
    values: &[],
};

pub const URL_SHARING_SERVICES: DestinationList = DestinationList {
    type_name: "URLSharingServices",
    values: &[],
};
