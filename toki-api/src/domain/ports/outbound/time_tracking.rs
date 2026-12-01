use async_trait::async_trait;
use time::Date;

use crate::domain::{
    models::{
        AbsenceChild, AbsenceDayDefault, AbsenceEntry, AbsenceType, Activity,
        CreateAbsencesRequest, CreateTimeEntryRequest, EditTimeEntryRequest, Project, ProjectId,
        SettledFlexBalance, TimeEntry, TimeEntryDayStatus, TimeTrackingCompany, TimerId,
        WeeklyStats,
    },
    TimeTrackingError,
};

/// Outbound port for time tracking operations.
///
/// This trait defines the contract that any time tracking provider
/// (Kleer, or future providers) must implement.
///
/// Note: The client is created per-request with the provider target user already resolved,
/// so user_id is not passed to individual provider methods.
#[async_trait]
pub trait TimeTrackingClient: Send + Sync + 'static {
    /// Get available projects for time tracking.
    async fn get_projects(&self) -> Result<Vec<Project>, TimeTrackingError>;

    /// Get available activities for a specific project.
    async fn get_activities(
        &self,
        project_id: &ProjectId,
        date_range: (Date, Date),
    ) -> Result<Vec<Activity>, TimeTrackingError>;

    // ========================================================================
    // Calendar/Time Entry Operations
    // ========================================================================

    /// Get time tracking statistics for a date range.
    async fn get_time_info(
        &self,
        date_range: (Date, Date),
    ) -> Result<WeeklyStats, TimeTrackingError>;

    /// Flex hours each hour booked on an activity gives, by activity name.
    fn flex_factor(&self, activity_name: &str) -> f64;

    /// Get the latest flex balance the provider has settled.
    ///
    /// Returns `None` when the provider keeps no flex balance for the user.
    async fn get_settled_flex_balance(
        &self,
    ) -> Result<Option<SettledFlexBalance>, TimeTrackingError>;

    /// Get time entries from the provider for a date range.
    ///
    /// Returns raw entries without local database augmentation.
    async fn get_time_entries(
        &self,
        date_range: (Date, Date),
    ) -> Result<Vec<TimeEntry>, TimeTrackingError>;

    /// Get date-level statuses from the provider for a date range.
    async fn get_time_entry_day_statuses(
        &self,
        date_range: (Date, Date),
    ) -> Result<Vec<TimeEntryDayStatus>, TimeTrackingError>;

    /// Lock a date range against further changes.
    ///
    /// Days that are already locked stay as they are.
    async fn lock_time_entries(&self, date_range: (Date, Date)) -> Result<(), TimeTrackingError>;

    /// Unlock a date range.
    ///
    /// The provider may leave days it refuses to unlock locked without an
    /// error; read the day statuses to see them.
    async fn unlock_time_entries(&self, date_range: (Date, Date)) -> Result<(), TimeTrackingError>;

    /// Create a new time entry.
    ///
    /// Returns the registration ID from the provider.
    async fn create_time_entry(
        &self,
        request: &CreateTimeEntryRequest,
    ) -> Result<TimerId, TimeTrackingError>;

    /// Edit an existing time entry.
    ///
    /// If the registration day changes, the provider may need to delete
    /// and recreate the entry. Returns the (possibly new) registration ID.
    async fn edit_time_entry(
        &self,
        request: &EditTimeEntryRequest,
    ) -> Result<TimerId, TimeTrackingError>;

    /// Delete a time entry.
    async fn delete_time_entry(&self, registration_id: &str) -> Result<(), TimeTrackingError>;

    /// Get available provider-backed absence types.
    async fn get_absence_types(&self) -> Result<Vec<AbsenceType>, TimeTrackingError>;

    /// Get registered children available for child-related absence reporting.
    async fn get_absence_children(&self) -> Result<Vec<AbsenceChild>, TimeTrackingError>;

    /// Get absence entries for a date range.
    async fn get_absences(
        &self,
        date_range: (Date, Date),
    ) -> Result<Vec<AbsenceEntry>, TimeTrackingError>;

    /// Get scheduled-hour defaults for absence reporting.
    async fn get_absence_day_defaults(
        &self,
        date_range: (Date, Date),
    ) -> Result<Vec<AbsenceDayDefault>, TimeTrackingError>;

    /// Create absence entries.
    async fn create_absences(
        &self,
        request: &CreateAbsencesRequest,
    ) -> Result<Vec<AbsenceEntry>, TimeTrackingError>;

    /// Delete a managed absence entry.
    async fn delete_absence(&self, absence_id: &str, date: Date) -> Result<(), TimeTrackingError>;
}

/// Outbound port for the configured company's project list, independent of any
/// user's bookable projects.
#[async_trait]
pub trait TimeTrackingProjectCatalog: Send + Sync + 'static {
    /// The provider company whose projects are listed.
    fn company(&self) -> &TimeTrackingCompany;

    /// Every active project in the company.
    async fn active_projects(&self) -> Result<Vec<Project>, TimeTrackingError>;
}
