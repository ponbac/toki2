use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use async_trait::async_trait;
use itertools::Itertools;
use time::{Date, OffsetDateTime};

use crate::domain::{
    models::{
        AbsenceChild, AbsenceDayDefault, AbsenceEntry, AbsenceType, ActiveTimer, Activity,
        CreateAbsencesRequest, CreateTimeEntryRequest, EditTimeEntryRequest, FlexBalance,
        NewTimerHistoryEntry, Project, ProjectId, TimeEntry, TimeEntryDayStatus, TimeEntryStatus,
        TimerHistoryEntry, UserId, WeeklyStats, DEFAULT_FLEX_FACTOR,
    },
    ports::{
        inbound::TimeTrackingService,
        outbound::{TimeTrackingClient, TimerHistoryRepository},
    },
    TimeTrackingError,
};

/// Implementation of the TimeTrackingService inbound port.
///
/// This service orchestrates time tracking operations by delegating to a
/// TimeTrackingClient (outbound port) and adding business logic.
///
/// Always requires a TimerHistoryRepository — the factory ensures one is provided.
pub struct TimeTrackingServiceImpl<C, R> {
    client: Arc<C>,
    timer_repo: Arc<R>,
}

impl<C, R> TimeTrackingServiceImpl<C, R> {
    pub fn new(client: Arc<C>, timer_repo: Arc<R>) -> Self {
        Self { client, timer_repo }
    }
}

impl<C: TimeTrackingClient, R> TimeTrackingServiceImpl<C, R> {
    fn time_entry_from_create_request(
        &self,
        request: &CreateTimeEntryRequest,
        registration_id: impl Into<String>,
    ) -> TimeEntry {
        let date = request.start_time.date();
        let hours = (request.end_time - request.start_time).whole_seconds() as f64 / 3600.0;

        TimeEntry::new(
            registration_id,
            request.project_id.clone(),
            request.project_name.clone(),
            request.activity_id.clone(),
            request.activity_name.clone(),
            date,
            hours,
        )
        .with_note(request.note.clone())
        .with_times(Some(request.start_time), Some(request.end_time))
        .with_week_number(date.iso_week())
        .with_status(TimeEntryStatus::Open)
        .with_flex_factor(self.client.flex_factor(&request.activity_name))
    }

    fn time_entry_from_edit_request(
        &self,
        request: &EditTimeEntryRequest,
        registration_id: impl Into<String>,
    ) -> TimeEntry {
        let date = request.start_time.date();
        let hours = (request.end_time - request.start_time).whole_seconds() as f64 / 3600.0;

        TimeEntry::new(
            registration_id,
            request.project_id.clone(),
            request.project_name.clone(),
            request.activity_id.clone(),
            request.activity_name.clone(),
            date,
            hours,
        )
        .with_note(request.note.clone())
        .with_times(Some(request.start_time), Some(request.end_time))
        .with_week_number(date.iso_week())
        .with_status(TimeEntryStatus::Open)
        .with_flex_factor(self.client.flex_factor(&request.activity_name))
    }

    fn trimmed_child_name(request: &CreateAbsencesRequest) -> Option<&str> {
        request
            .child
            .as_deref()
            .map(str::trim)
            .filter(|child| !child.is_empty())
    }

    fn validate_create_absences(request: &CreateAbsencesRequest) -> Result<(), TimeTrackingError> {
        if request.days.is_empty() {
            return Err(TimeTrackingError::InvalidInput(
                "At least one absence day is required".to_string(),
            ));
        }

        if request.absence_type.requires_child() && Self::trimmed_child_name(request).is_none() {
            return Err(TimeTrackingError::InvalidInput(
                "Child name is required for this absence type".to_string(),
            ));
        }

        let mut dates = HashSet::new();
        for day in &request.days {
            if !dates.insert(day.date) {
                return Err(TimeTrackingError::InvalidInput(format!(
                    "Duplicate absence date: {}",
                    day.date
                )));
            }
            if !day.hours.is_finite() || day.hours <= 0.0 {
                return Err(TimeTrackingError::InvalidInput(
                    "Absence hours must be greater than 0".to_string(),
                ));
            }
            if day.hours > 24.0 {
                return Err(TimeTrackingError::InvalidInput(
                    "Absence hours cannot exceed 24 per day".to_string(),
                ));
            }
        }

        Ok(())
    }

    fn validate_registered_child(
        requested_child: &str,
        children: &[AbsenceChild],
    ) -> Result<(), TimeTrackingError> {
        if children.is_empty() {
            return Err(TimeTrackingError::InvalidInput(
                "Register a child in Kleer before reporting this absence type".to_string(),
            ));
        }

        if !children
            .iter()
            .any(|registered| registered.name == requested_child)
        {
            return Err(TimeTrackingError::InvalidInput(
                "Select a registered child for this absence type".to_string(),
            ));
        }

        Ok(())
    }
}

#[async_trait]
impl<C: TimeTrackingClient, R: TimerHistoryRepository> TimeTrackingService
    for TimeTrackingServiceImpl<C, R>
{
    // ========================================================================
    // Active Timer Operations (local DB via TimerHistoryRepository)
    // ========================================================================

    async fn get_active_timer(
        &self,
        user_id: &UserId,
    ) -> Result<Option<ActiveTimer>, TimeTrackingError> {
        self.timer_repo.get_active_timer(user_id).await
    }

    fn timer_flex_factor(&self, timer: &ActiveTimer) -> f64 {
        timer
            .activity_name
            .as_deref()
            .map_or(DEFAULT_FLEX_FACTOR, |name| self.client.flex_factor(name))
    }

    async fn start_timer(
        &self,
        user_id: &UserId,
        timer: &ActiveTimer,
    ) -> Result<(), TimeTrackingError> {
        // Business logic: Check if a timer is already running
        if self.timer_repo.get_active_timer(user_id).await?.is_some() {
            return Err(TimeTrackingError::TimerAlreadyRunning);
        }

        self.timer_repo.create_timer(user_id, timer).await
    }

    async fn stop_timer(&self, user_id: &UserId) -> Result<(), TimeTrackingError> {
        self.timer_repo.delete_timer(user_id).await
    }

    async fn save_timer(
        &self,
        user_id: &UserId,
        note: Option<String>,
    ) -> Result<TimeEntry, TimeTrackingError> {
        // Get the active timer
        let active_timer = self
            .timer_repo
            .get_active_timer(user_id)
            .await?
            .ok_or(TimeTrackingError::NoTimerRunning)?;

        // Compute times
        let end_time = OffsetDateTime::now_utc();

        // Build the create request
        let req = CreateTimeEntryRequest {
            project_id: active_timer
                .project_id
                .clone()
                .ok_or_else(|| TimeTrackingError::unknown("project id not set on timer"))?,
            project_name: active_timer
                .project_name
                .clone()
                .ok_or_else(|| TimeTrackingError::unknown("project name not set on timer"))?,
            activity_id: active_timer
                .activity_id
                .clone()
                .ok_or_else(|| TimeTrackingError::unknown("activity id not set on timer"))?,
            activity_name: active_timer
                .activity_name
                .clone()
                .ok_or_else(|| TimeTrackingError::unknown("activity name not set on timer"))?,
            start_time: active_timer.started_at,
            end_time,
            note: note.unwrap_or_else(|| active_timer.note.clone()),
        };

        // Create time entry in the provider
        let timer_id = self.client.create_time_entry(&req).await?;
        let created_entry = self.time_entry_from_create_request(&req, timer_id.to_string());

        // Mark the active timer as finished
        self.timer_repo
            .save_timer_finished(user_id, &end_time, timer_id.as_str())
            .await?;

        Ok(created_entry)
    }

    async fn edit_timer(
        &self,
        user_id: &UserId,
        timer: &ActiveTimer,
    ) -> Result<(), TimeTrackingError> {
        self.timer_repo.update_timer(user_id, timer).await
    }

    // ========================================================================
    // Project/Activity Lookups
    // ========================================================================

    async fn get_projects(&self) -> Result<Vec<Project>, TimeTrackingError> {
        self.client.get_projects().await
    }

    async fn get_activities(
        &self,
        project_id: &ProjectId,
        date_range: (Date, Date),
    ) -> Result<Vec<Activity>, TimeTrackingError> {
        self.client.get_activities(project_id, date_range).await
    }

    // ========================================================================
    // Calendar/Time Entry Operations
    // ========================================================================

    async fn get_time_info(
        &self,
        date_range: (Date, Date),
    ) -> Result<WeeklyStats, TimeTrackingError> {
        self.client.get_time_info(date_range).await
    }

    async fn get_flex_balance(
        &self,
        through: Date,
    ) -> Result<Option<FlexBalance>, TimeTrackingError> {
        let Some(settled) = self.client.get_settled_flex_balance().await? else {
            return Ok(None);
        };
        if through < settled.through {
            return Err(TimeTrackingError::InvalidInput(format!(
                "The flex balance is settled through {}; choose that day or later",
                settled.through
            )));
        }

        let estimated_hours = match settled.through.next_day() {
            Some(from) if from <= through => {
                self.client
                    .get_time_info((from, through))
                    .await?
                    .period_flex_hours
            }
            _ => 0.0,
        };

        Ok(Some(FlexBalance {
            settled,
            estimated_hours,
            through,
        }))
    }

    async fn get_time_entries(
        &self,
        user_id: &UserId,
        date_range: (Date, Date),
        unique: bool,
    ) -> Result<Vec<TimeEntry>, TimeTrackingError> {
        // Get entries from the provider
        let mut entries = self.client.get_time_entries(date_range).await?;

        // Merge with local timer history
        let history = self.timer_repo.get_history(user_id).await?;

        // Build a map of registration_id -> (start_time, end_time)
        let history_map: HashMap<String, _> = history
            .into_iter()
            .filter_map(|h| {
                h.registration_id
                    .map(|reg_id| (reg_id, (h.start_time, h.end_time)))
            })
            .collect();

        // Augment entries with local start/end times
        entries = entries
            .into_iter()
            .map(|entry| {
                if let Some((start_time, end_time)) = history_map.get(&entry.registration_id) {
                    entry.with_times(Some(*start_time), *end_time)
                } else {
                    entry
                }
            })
            .collect();

        // Sort by date (descending) then by start_time (descending)
        entries.sort_by(|a, b| {
            let date_cmp = b.date.cmp(&a.date);
            if date_cmp == std::cmp::Ordering::Equal {
                b.start_time.cmp(&a.start_time)
            } else {
                date_cmp
            }
        });

        // Apply unique filter if requested
        if unique {
            entries = entries
                .into_iter()
                .unique_by(|entry| {
                    format!(
                        "{}-{}-{}",
                        entry.project_name,
                        entry.activity_name,
                        entry.note.as_ref().unwrap_or(&String::new())
                    )
                })
                .collect();
        }

        Ok(entries)
    }

    async fn get_time_entry_day_statuses(
        &self,
        date_range: (Date, Date),
    ) -> Result<Vec<TimeEntryDayStatus>, TimeTrackingError> {
        self.client.get_time_entry_day_statuses(date_range).await
    }

    async fn lock_time_entries(&self, date_range: (Date, Date)) -> Result<(), TimeTrackingError> {
        ensure_ordered_range(date_range)?;
        self.client.lock_time_entries(date_range).await
    }

    async fn unlock_time_entries(
        &self,
        date_range: (Date, Date),
    ) -> Result<Vec<Date>, TimeTrackingError> {
        ensure_ordered_range(date_range)?;
        self.client.unlock_time_entries(date_range).await?;

        let statuses = self.client.get_time_entry_day_statuses(date_range).await?;
        Ok(statuses
            .into_iter()
            .filter(|day| day.status != TimeEntryStatus::Open)
            .map(|day| day.date)
            .collect())
    }

    async fn create_time_entry(
        &self,
        user_id: &UserId,
        request: &CreateTimeEntryRequest,
    ) -> Result<TimeEntry, TimeTrackingError> {
        // Create in provider
        let registration_id = self.client.create_time_entry(request).await?;
        let created_entry =
            self.time_entry_from_create_request(request, registration_id.to_string());

        // Persist to local timer history
        let entry = NewTimerHistoryEntry {
            user_id: *user_id,
            registration_id: registration_id.to_string(),
            start_time: request.start_time,
            end_time: request.end_time,
            project_id: Some(request.project_id.clone()),
            project_name: Some(request.project_name.clone()),
            activity_id: Some(request.activity_id.clone()),
            activity_name: Some(request.activity_name.clone()),
            note: request.note.clone(),
        };

        if let Err(e) = self.timer_repo.create_finished(&entry).await {
            tracing::error!("Failed to persist timer to local history: {:?}", e);
            // Don't fail the request - the provider entry was created successfully
        }

        Ok(created_entry)
    }

    async fn edit_time_entry(
        &self,
        request: &EditTimeEntryRequest,
    ) -> Result<TimeEntry, TimeTrackingError> {
        // Edit in provider (may return a new registration ID if day changed)
        let new_registration_id = self.client.edit_time_entry(request).await?;
        let updated_entry =
            self.time_entry_from_edit_request(request, new_registration_id.to_string());

        // Update local timer history
        // Check if we have a local record for this registration
        if self
            .timer_repo
            .get_by_registration_id(&request.registration_id)
            .await?
            .is_some()
        {
            // Check if registration ID changed (day changed)
            if new_registration_id.as_str() != request.registration_id {
                // Update both registration ID and times
                if let Err(e) = self
                    .timer_repo
                    .update_registration_and_times(
                        &request.registration_id,
                        new_registration_id.as_str(),
                        &request.start_time,
                        &request.end_time,
                    )
                    .await
                {
                    tracing::error!("Failed to update timer history: {:?}", e);
                }
            } else {
                // Just update times
                if let Err(e) = self
                    .timer_repo
                    .update_times(
                        &request.registration_id,
                        &request.start_time,
                        &request.end_time,
                    )
                    .await
                {
                    tracing::error!("Failed to update timer times: {:?}", e);
                }
            }
        }

        Ok(updated_entry)
    }

    async fn delete_time_entry(&self, registration_id: &str) -> Result<(), TimeTrackingError> {
        // Delete from provider
        self.client.delete_time_entry(registration_id).await
        // Note: We don't delete from local timer history - it serves as an audit log
    }

    async fn get_absences(
        &self,
        date_range: (Date, Date),
    ) -> Result<Vec<AbsenceEntry>, TimeTrackingError> {
        self.client.get_absences(date_range).await
    }

    async fn get_absence_types(&self) -> Result<Vec<AbsenceType>, TimeTrackingError> {
        self.client.get_absence_types().await
    }

    async fn get_absence_children(&self) -> Result<Vec<AbsenceChild>, TimeTrackingError> {
        self.client.get_absence_children().await
    }

    async fn get_absence_day_defaults(
        &self,
        date_range: (Date, Date),
    ) -> Result<Vec<AbsenceDayDefault>, TimeTrackingError> {
        self.client.get_absence_day_defaults(date_range).await
    }

    async fn create_absences(
        &self,
        request: &CreateAbsencesRequest,
    ) -> Result<Vec<AbsenceEntry>, TimeTrackingError> {
        Self::validate_create_absences(request)?;
        let available_types = self.client.get_absence_types().await?;
        if !available_types.contains(&request.absence_type) {
            return Err(TimeTrackingError::InvalidInput(
                "This absence type is not available in Kleer".to_string(),
            ));
        }
        if request.absence_type.requires_child() {
            let child = Self::trimmed_child_name(request)
                .expect("create_absences validates child-related absences before child lookup");
            let children = self.client.get_absence_children().await?;
            Self::validate_registered_child(child, &children)?;
        }
        self.client.create_absences(request).await
    }

    async fn delete_absence(&self, absence_id: &str, date: Date) -> Result<(), TimeTrackingError> {
        self.client.delete_absence(absence_id, date).await
    }

    async fn get_timer_history(
        &self,
        user_id: &UserId,
    ) -> Result<Vec<TimerHistoryEntry>, TimeTrackingError> {
        self.timer_repo.get_history(user_id).await
    }
}

/// A provider may read a reversed range as its mirror image, so stop it here.
fn ensure_ordered_range((from, to): (Date, Date)) -> Result<(), TimeTrackingError> {
    if from > to {
        return Err(TimeTrackingError::InvalidInput(
            "The start date must not be after the end date".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::models::{CreateAbsenceDay, SettledFlexBalance, TimerHistoryId, TimerId};
    use std::sync::Mutex;
    use time::Duration;

    #[derive(Default)]
    struct MockTimeTrackingClient {
        created_request: Mutex<Option<CreateTimeEntryRequest>>,
        absence_types: Vec<AbsenceType>,
        absence_children: Vec<AbsenceChild>,
        settled_flex: Option<SettledFlexBalance>,
        time_info_ranges: Mutex<Vec<(Date, Date)>>,
        day_statuses: Vec<TimeEntryDayStatus>,
        changed_ranges: Mutex<Vec<(Date, Date)>>,
    }

    #[async_trait]
    impl TimeTrackingClient for MockTimeTrackingClient {
        async fn get_projects(&self) -> Result<Vec<Project>, TimeTrackingError> {
            unused_mock_method()
        }

        async fn get_activities(
            &self,
            _project_id: &ProjectId,
            _date_range: (Date, Date),
        ) -> Result<Vec<Activity>, TimeTrackingError> {
            unused_mock_method()
        }

        async fn get_time_info(
            &self,
            date_range: (Date, Date),
        ) -> Result<WeeklyStats, TimeTrackingError> {
            self.time_info_ranges.lock().unwrap().push(date_range);
            Ok(WeeklyStats::new(100.11, 104.0, 0.0))
        }

        fn flex_factor(&self, activity_name: &str) -> f64 {
            match activity_name {
                "Double flex" => 2.0,
                _ => DEFAULT_FLEX_FACTOR,
            }
        }

        async fn get_settled_flex_balance(
            &self,
        ) -> Result<Option<SettledFlexBalance>, TimeTrackingError> {
            Ok(self.settled_flex.clone())
        }

        async fn get_time_entries(
            &self,
            _date_range: (Date, Date),
        ) -> Result<Vec<TimeEntry>, TimeTrackingError> {
            unused_mock_method()
        }

        async fn get_time_entry_day_statuses(
            &self,
            _date_range: (Date, Date),
        ) -> Result<Vec<TimeEntryDayStatus>, TimeTrackingError> {
            Ok(self.day_statuses.clone())
        }

        async fn lock_time_entries(
            &self,
            date_range: (Date, Date),
        ) -> Result<(), TimeTrackingError> {
            self.changed_ranges.lock().unwrap().push(date_range);
            Ok(())
        }

        async fn unlock_time_entries(
            &self,
            date_range: (Date, Date),
        ) -> Result<(), TimeTrackingError> {
            self.changed_ranges.lock().unwrap().push(date_range);
            Ok(())
        }

        async fn create_time_entry(
            &self,
            request: &CreateTimeEntryRequest,
        ) -> Result<TimerId, TimeTrackingError> {
            *self.created_request.lock().unwrap() = Some(request.clone());
            Ok(TimerId::new("entry-1"))
        }

        async fn edit_time_entry(
            &self,
            _request: &EditTimeEntryRequest,
        ) -> Result<TimerId, TimeTrackingError> {
            unused_mock_method()
        }

        async fn delete_time_entry(&self, _registration_id: &str) -> Result<(), TimeTrackingError> {
            unused_mock_method()
        }

        async fn get_absence_types(&self) -> Result<Vec<AbsenceType>, TimeTrackingError> {
            Ok(self.absence_types.clone())
        }

        async fn get_absence_children(&self) -> Result<Vec<AbsenceChild>, TimeTrackingError> {
            Ok(self.absence_children.clone())
        }

        async fn get_absences(
            &self,
            _date_range: (Date, Date),
        ) -> Result<Vec<AbsenceEntry>, TimeTrackingError> {
            unused_mock_method()
        }

        async fn get_absence_day_defaults(
            &self,
            _date_range: (Date, Date),
        ) -> Result<Vec<AbsenceDayDefault>, TimeTrackingError> {
            unused_mock_method()
        }

        async fn create_absences(
            &self,
            _request: &CreateAbsencesRequest,
        ) -> Result<Vec<AbsenceEntry>, TimeTrackingError> {
            unused_mock_method()
        }

        async fn delete_absence(
            &self,
            _absence_id: &str,
            _date: Date,
        ) -> Result<(), TimeTrackingError> {
            unused_mock_method()
        }
    }

    struct MockTimerHistoryRepository {
        active_timer: Mutex<Option<ActiveTimer>>,
        saved_end_time: Mutex<Option<OffsetDateTime>>,
    }

    #[async_trait]
    impl TimerHistoryRepository for MockTimerHistoryRepository {
        async fn get_active_timer(
            &self,
            _user_id: &UserId,
        ) -> Result<Option<ActiveTimer>, TimeTrackingError> {
            Ok(self.active_timer.lock().unwrap().clone())
        }

        async fn create_timer(
            &self,
            _user_id: &UserId,
            _timer: &ActiveTimer,
        ) -> Result<(), TimeTrackingError> {
            unused_mock_method()
        }

        async fn update_timer(
            &self,
            _user_id: &UserId,
            _timer: &ActiveTimer,
        ) -> Result<(), TimeTrackingError> {
            unused_mock_method()
        }

        async fn delete_timer(&self, _user_id: &UserId) -> Result<(), TimeTrackingError> {
            unused_mock_method()
        }

        async fn save_timer_finished(
            &self,
            _user_id: &UserId,
            end_time: &OffsetDateTime,
            _registration_id: &str,
        ) -> Result<(), TimeTrackingError> {
            *self.saved_end_time.lock().unwrap() = Some(*end_time);
            Ok(())
        }

        async fn get_history(
            &self,
            _user_id: &UserId,
        ) -> Result<Vec<TimerHistoryEntry>, TimeTrackingError> {
            unused_mock_method()
        }

        async fn get_by_registration_id(
            &self,
            _registration_id: &str,
        ) -> Result<Option<TimerHistoryEntry>, TimeTrackingError> {
            unused_mock_method()
        }

        async fn create_finished(
            &self,
            _entry: &NewTimerHistoryEntry,
        ) -> Result<TimerHistoryId, TimeTrackingError> {
            unused_mock_method()
        }

        async fn update_times(
            &self,
            _registration_id: &str,
            _start_time: &OffsetDateTime,
            _end_time: &OffsetDateTime,
        ) -> Result<(), TimeTrackingError> {
            unused_mock_method()
        }

        async fn update_registration_and_times(
            &self,
            _old_registration_id: &str,
            _new_registration_id: &str,
            _start_time: &OffsetDateTime,
            _end_time: &OffsetDateTime,
        ) -> Result<(), TimeTrackingError> {
            unused_mock_method()
        }
    }

    fn unused_mock_method<T>() -> Result<T, TimeTrackingError> {
        panic!("test called an unexpected mock method")
    }

    #[tokio::test]
    async fn save_timer_uses_current_time_without_future_bonus() {
        let started_at = OffsetDateTime::now_utc() - Duration::minutes(20);
        let active_timer = ActiveTimer::new(started_at)
            .with_project("project-1", "Project")
            .with_activity("activity-1", "Activity")
            .with_note("note");
        let client = Arc::new(MockTimeTrackingClient::default());
        let repo = Arc::new(MockTimerHistoryRepository {
            active_timer: Mutex::new(Some(active_timer)),
            saved_end_time: Mutex::new(None),
        });
        let service = TimeTrackingServiceImpl::new(client.clone(), repo.clone());
        let user_id = UserId::new(1);

        let before_save = OffsetDateTime::now_utc();
        let saved_entry = service.save_timer(&user_id, None).await.unwrap();
        let after_save = OffsetDateTime::now_utc();

        let provider_request = client.created_request.lock().unwrap().clone().unwrap();
        let history_end_time = repo.saved_end_time.lock().unwrap().unwrap();

        assert!(provider_request.end_time >= before_save);
        assert!(provider_request.end_time <= after_save);
        assert_eq!(history_end_time, provider_request.end_time);
        assert_eq!(saved_entry.end_time, Some(provider_request.end_time));
    }

    #[tokio::test]
    async fn a_timer_and_its_entry_carry_the_activitys_flex_factor() {
        for (activity, factor) in [("Double flex", 2.0), ("Development", 1.0)] {
            let timer = ActiveTimer::new(OffsetDateTime::now_utc())
                .with_project("project-1", "Project")
                .with_activity("activity-1", activity);
            let repo = Arc::new(MockTimerHistoryRepository {
                active_timer: Mutex::new(Some(timer.clone())),
                saved_end_time: Mutex::new(None),
            });
            let service =
                TimeTrackingServiceImpl::new(Arc::new(MockTimeTrackingClient::default()), repo);

            assert_eq!(service.timer_flex_factor(&timer), factor);
            let entry = service.save_timer(&UserId::new(1), None).await.unwrap();
            assert_eq!(entry.flex_factor, factor);

            let now = OffsetDateTime::now_utc();
            let edited = service.time_entry_from_edit_request(
                &EditTimeEntryRequest {
                    registration_id: "1".to_string(),
                    project_id: "project-1".into(),
                    project_name: "Project".to_string(),
                    activity_id: "activity-1".into(),
                    activity_name: activity.to_string(),
                    start_time: now,
                    end_time: now,
                    note: String::new(),
                },
                "1",
            );
            assert_eq!(edited.flex_factor, factor);
        }

        let service = TimeTrackingServiceImpl::new(
            Arc::new(MockTimeTrackingClient::default()),
            Arc::new(MockTimerHistoryRepository {
                active_timer: Mutex::new(None),
                saved_end_time: Mutex::new(None),
            }),
        );
        let without_activity = ActiveTimer::new(OffsetDateTime::now_utc());
        assert_eq!(service.timer_flex_factor(&without_activity), 1.0);
    }

    #[tokio::test]
    async fn a_reversed_range_never_reaches_the_provider() {
        let date = |day| Date::from_calendar_date(2026, time::Month::October, day).unwrap();
        let client = Arc::new(MockTimeTrackingClient::default());
        let repo = Arc::new(MockTimerHistoryRepository {
            active_timer: Mutex::new(None),
            saved_end_time: Mutex::new(None),
        });
        let service = TimeTrackingServiceImpl::new(client.clone(), repo);
        let reversed = (date(30), date(26));

        assert!(matches!(
            service.lock_time_entries(reversed).await,
            Err(TimeTrackingError::InvalidInput(_))
        ));
        assert!(matches!(
            service.unlock_time_entries(reversed).await,
            Err(TimeTrackingError::InvalidInput(_))
        ));
        assert!(client.changed_ranges.lock().unwrap().is_empty());

        service
            .lock_time_entries((date(26), date(26)))
            .await
            .unwrap();
        assert_eq!(client.changed_ranges.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn unlocking_reports_the_days_the_provider_kept_locked() {
        let date = |day| Date::from_calendar_date(2026, time::Month::October, day).unwrap();
        let client = Arc::new(MockTimeTrackingClient {
            day_statuses: vec![
                TimeEntryDayStatus {
                    date: date(22),
                    status: TimeEntryStatus::Certified,
                },
                TimeEntryDayStatus {
                    date: date(23),
                    status: TimeEntryStatus::Approved,
                },
                TimeEntryDayStatus {
                    date: date(26),
                    status: TimeEntryStatus::Open,
                },
            ],
            ..Default::default()
        });
        let repo = Arc::new(MockTimerHistoryRepository {
            active_timer: Mutex::new(None),
            saved_end_time: Mutex::new(None),
        });
        let service = TimeTrackingServiceImpl::new(client.clone(), repo);

        let still_locked = service
            .unlock_time_entries((date(22), date(26)))
            .await
            .unwrap();

        assert_eq!(still_locked, [date(22), date(23)]);
    }

    #[tokio::test]
    async fn flex_balance_estimates_the_days_after_the_settled_balance() {
        let date = |month, day| Date::from_calendar_date(2026, month, day).unwrap();
        let client = Arc::new(MockTimeTrackingClient {
            settled_flex: Some(SettledFlexBalance {
                hours: 101.09,
                through: date(time::Month::September, 30),
            }),
            ..Default::default()
        });
        let repo = Arc::new(MockTimerHistoryRepository {
            active_timer: Mutex::new(None),
            saved_end_time: Mutex::new(None),
        });
        let service = TimeTrackingServiceImpl::new(client.clone(), repo);

        let balance = service
            .get_flex_balance(date(time::Month::October, 19))
            .await
            .unwrap()
            .unwrap();
        assert!((balance.estimated_hours - -3.89).abs() < 1e-9);
        assert!((balance.hours() - 97.2).abs() < 1e-9);
        assert_eq!(
            client.time_info_ranges.lock().unwrap().as_slice(),
            [(
                date(time::Month::October, 1),
                date(time::Month::October, 19)
            )]
        );

        let balance = service
            .get_flex_balance(date(time::Month::September, 30))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(balance.estimated_hours, 0.0);
        assert_eq!(client.time_info_ranges.lock().unwrap().len(), 1);

        assert!(matches!(
            service
                .get_flex_balance(date(time::Month::August, 31))
                .await,
            Err(TimeTrackingError::InvalidInput(_))
        ));
    }

    #[test]
    fn create_absences_validation_rejects_invalid_requests() {
        let date = Date::from_calendar_date(2026, time::Month::May, 20).unwrap();
        let valid_day = CreateAbsenceDay { date, hours: 8.0 };
        let valid = CreateAbsencesRequest {
            absence_type: AbsenceType::Vacation,
            child: None,
            comment: String::new(),
            days: vec![valid_day.clone()],
        };

        assert!(TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_create_absences(&valid).is_ok());

        let mut invalid = valid.clone();
        invalid.days = Vec::new();
        assert!(matches!(
            TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_create_absences(&invalid),
            Err(TimeTrackingError::InvalidInput(_))
        ));

        let mut invalid = valid.clone();
        invalid.days = vec![valid_day.clone(), valid_day.clone()];
        assert!(matches!(
            TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_create_absences(&invalid),
            Err(TimeTrackingError::InvalidInput(_))
        ));

        for hours in [0.0, -1.0, f64::NAN, 24.25] {
            let mut invalid = valid.clone();
            invalid.days = vec![CreateAbsenceDay { date, hours }];
            assert!(matches!(
                TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_create_absences(&invalid),
                Err(TimeTrackingError::InvalidInput(_))
            ));
        }

        let invalid = CreateAbsencesRequest {
            absence_type: AbsenceType::ParentalLeave,
            child: Some(" ".to_string()),
            comment: String::new(),
            days: vec![valid_day.clone()],
        };
        assert!(matches!(
            TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_create_absences(&invalid),
            Err(TimeTrackingError::InvalidInput(_))
        ));

        let valid = CreateAbsencesRequest {
            absence_type: AbsenceType::Furlough,
            child: None,
            comment: String::new(),
            days: vec![valid_day],
        };
        assert!(TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_create_absences(&valid).is_ok());
    }

    #[tokio::test]
    async fn create_absences_rejects_unavailable_absence_type() {
        let date = Date::from_calendar_date(2026, time::Month::May, 20).unwrap();
        let client = Arc::new(MockTimeTrackingClient {
            created_request: Mutex::new(None),
            absence_types: vec![AbsenceType::Vacation],
            absence_children: Vec::new(),
            ..Default::default()
        });
        let repo = Arc::new(MockTimerHistoryRepository {
            active_timer: Mutex::new(None),
            saved_end_time: Mutex::new(None),
        });
        let service = TimeTrackingServiceImpl::new(client, repo);

        let error = service
            .create_absences(&CreateAbsencesRequest {
                absence_type: AbsenceType::Sick,
                child: None,
                comment: String::new(),
                days: vec![CreateAbsenceDay { date, hours: 8.0 }],
            })
            .await
            .unwrap_err();

        assert!(
            matches!(error, TimeTrackingError::InvalidInput(message) if message == "This absence type is not available in Kleer")
        );
    }

    #[test]
    fn registered_child_validation_requires_matching_child() {
        let date = Date::from_calendar_date(2026, time::Month::May, 20).unwrap();
        let request = CreateAbsencesRequest {
            absence_type: AbsenceType::Childcare,
            child: Some("Barn1".to_string()),
            comment: String::new(),
            days: vec![CreateAbsenceDay { date, hours: 8.0 }],
        };
        let children = vec![AbsenceChild {
            name: "Barn1".to_string(),
            birth_date: Some(date),
        }];

        let child = TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::trimmed_child_name(&request).unwrap();
        assert!(TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_registered_child(child, &children).is_ok());

        let error = TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_registered_child(child, &[])
            .unwrap_err();
        assert!(
            matches!(error, TimeTrackingError::InvalidInput(message) if message == "Register a child in Kleer before reporting this absence type")
        );

        let error = TimeTrackingServiceImpl::<MockTimeTrackingClient, MockTimerHistoryRepository>::validate_registered_child(
            "Other",
            &children,
        )
        .unwrap_err();
        assert!(
            matches!(error, TimeTrackingError::InvalidInput(message) if message == "Select a registered child for this absence type")
        );
    }
}
