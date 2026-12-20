//! Optional named arguments for the array and file extraction workflows.

use std::path::PathBuf;

use rayon::prelude::*;

use crate::params::ExtractionParameters;
use crate::{
    ExtractionResult, FeatureValue, HostArray, ImageSettings, Output, Result, Settings,
    TransformSettings, extract, extract_files,
};

/// An independent ROI extraction that can run in [`extract_batch`].
pub trait BatchCase: Sync {
    /// Evaluate this case, preserving its individual settings and geometry.
    fn extract_roi(&self) -> Result<ExtractionResult<FeatureValue>>;
}

impl BatchCase for ArrayExtraction<'_> {
    fn extract_roi(&self) -> Result<ExtractionResult<FeatureValue>> {
        self.roi()
    }
}

impl BatchCase for FileExtraction {
    fn extract_roi(&self) -> Result<ExtractionResult<FeatureValue>> {
        self.roi()
    }
}

/// Run ROI extractions in input order with at most `max_workers` cases in flight.
///
/// Pass a slice of [`ArrayExtraction`] or [`FileExtraction`] builders. Each entry
/// in the returned vector holds that case's result or error. The shared Rayon
/// pool also serves the parallel work inside each extraction.
///
/// # Errors
/// [`crate::Error::InvalidInput`] if `max_workers` is zero.
///
/// ```no_run
/// use radiomics::{FileExtraction, extract_batch};
/// # fn main() -> radiomics::Result<()> {
/// let cases = [
///     FileExtraction::new("a.nii.gz", "a-mask.nii.gz"),
///     FileExtraction::new("b.nii.gz", "b-mask.nii.gz"),
/// ];
/// for (index, result) in extract_batch(&cases, 2)?.into_iter().enumerate() {
///     println!("case {index} returned {} features", result?.features.len());
/// }
/// # Ok(())
/// # }
/// ```
pub fn extract_batch(
    cases: &[impl BatchCase],
    max_workers: usize,
) -> Result<Vec<Result<ExtractionResult<FeatureValue>>>> {
    if max_workers == 0 {
        return Err(crate::Error::InvalidInput(
            "max_workers must be positive".into(),
        ));
    }
    if max_workers == 1 {
        return Ok(cases.iter().map(BatchCase::extract_roi).collect());
    }
    let mut results = Vec::with_capacity(cases.len());
    // Explicit windows also bound the number of live volumes when an inner
    // parallel operation lets a Rayon worker pick up another case.
    for window in cases.chunks(max_workers) {
        results.extend(
            window
                .par_iter()
                .map(BatchCase::extract_roi)
                .collect::<Vec<_>>(),
        );
    }
    Ok(results)
}

/// Build an [`extract`] call, borrowing the image and label mask.
///
/// ```
/// use radiomics::{ArrayExtraction, HostArray, Settings, ndarray::ArrayD};
/// # fn main() -> radiomics::Result<()> {
/// let image = HostArray::from(ArrayD::from_elem(vec![3, 4], 7_i16));
/// let mask = HostArray::from(ArrayD::from_elem(vec![3, 4], 1_u8));
/// let result = ArrayExtraction::new(&image, &mask)
///     .spacing([2.0, 1.0])
///     .settings(Settings {
///         features: vec!["firstorder_Mean".into()],
///         ..Settings::default()
///     })
///     .roi()?;
/// assert_eq!(result.metadata.roi_voxels, 12);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
#[must_use]
pub struct ArrayExtraction<'a> {
    image: &'a HostArray,
    mask: &'a HostArray,
    settings: Settings,
    transforms: TransformSettings,
    spacing: Option<Vec<f64>>,
}

impl<'a> ArrayExtraction<'a> {
    /// Start with default features on the original image and unit spacing.
    pub fn new(image: &'a HostArray, mask: &'a HostArray) -> Self {
        Self {
            image,
            mask,
            settings: Settings::default(),
            transforms: TransformSettings::default(),
            spacing: None,
        }
    }

    /// Set millimetres per axis in array order.
    pub fn spacing(mut self, spacing: impl Into<Vec<f64>>) -> Self {
        self.spacing = Some(spacing.into());
        self
    }

    /// Set feature selection, preprocessing and numerical conventions.
    pub fn settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// Set the original and derived images to evaluate.
    pub fn transforms(mut self, transforms: TransformSettings) -> Self {
        self.transforms = transforms;
        self
    }

    /// Extract one scalar per selected feature. Errors are those of [`extract`].
    pub fn roi(&self) -> Result<ExtractionResult<FeatureValue>> {
        self.run(Output::Roi)
    }

    /// Extract with any delivery mode. Errors are those of [`extract`].
    pub fn run(&self, output: Output<'_>) -> Result<ExtractionResult<FeatureValue>> {
        extract(
            self.image,
            self.mask,
            &self.settings,
            &self.transforms,
            self.spacing.as_deref(),
            output,
        )
    }
}

/// Build an [`extract_files`] call. Files are read only when extraction runs.
///
/// ```no_run
/// use radiomics::{FileExtraction, params::ExtractionParameters};
/// # fn main() -> radiomics::Result<()> {
/// let params = ExtractionParameters::from_file("params.yaml", 3)?;
/// let result = FileExtraction::new("image.nii.gz", "mask.nii.gz")
///     .parameters(params)
///     .roi()?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
#[must_use]
pub struct FileExtraction {
    image: PathBuf,
    mask: PathBuf,
    params: ExtractionParameters,
}

impl FileExtraction {
    /// Start with default features and the physical grid of the input files.
    pub fn new(image: impl Into<PathBuf>, mask: impl Into<PathBuf>) -> Self {
        Self {
            image: image.into(),
            mask: mask.into(),
            params: ExtractionParameters::default(),
        }
    }

    /// Replace all three settings blocks. Later calls can replace individual blocks.
    pub fn parameters(mut self, params: ExtractionParameters) -> Self {
        self.params = params;
        self
    }

    /// Set feature selection, preprocessing and numerical conventions.
    pub fn settings(mut self, settings: Settings) -> Self {
        self.params.settings = settings;
        self
    }

    /// Set mask correction and spatial resampling.
    pub fn image_settings(mut self, image_settings: ImageSettings) -> Self {
        self.params.image_settings = image_settings;
        self
    }

    /// Set the original and derived images to evaluate.
    pub fn transforms(mut self, transforms: TransformSettings) -> Self {
        self.params.transforms = transforms;
        self
    }

    /// Extract one scalar per selected feature. Errors are those of [`extract_files`].
    pub fn roi(&self) -> Result<ExtractionResult<FeatureValue>> {
        self.run(Output::Roi)
    }

    /// Extract with any delivery mode. Errors are those of [`extract_files`].
    pub fn run(&self, output: Output<'_>) -> Result<ExtractionResult<FeatureValue>> {
        extract_files(
            &self.image,
            &self.mask,
            &self.params.settings,
            &self.params.image_settings,
            &self.params.transforms,
            output,
        )
    }
}
