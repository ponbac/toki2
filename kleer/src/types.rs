use serde::{Deserialize, Serialize};
use time::Date;

fn optional_string_from_any<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(value)) => Ok(Some(value)),
        Some(serde_json::Value::Number(value)) => Ok(Some(value.to_string())),
        Some(value) => Err(serde::de::Error::custom(format!(
            "expected string, number, or null, got {value}"
        ))),
    }
}

fn payroll_children_from_any<'de, D>(deserializer: D) -> Result<Vec<KleerPayrollChild>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    parse_payroll_children_value(value.unwrap_or(serde_json::Value::Null))
        .map_err(serde::de::Error::custom)
}

fn parse_payroll_children_value(
    value: serde_json::Value,
) -> Result<Vec<KleerPayrollChild>, serde_json::Error> {
    match value {
        serde_json::Value::Null => Ok(Vec::new()),
        serde_json::Value::Array(values) => values
            .into_iter()
            .map(parse_payroll_children_value)
            .collect::<Result<Vec<_>, _>>()
            .map(|children| children.into_iter().flatten().collect()),
        serde_json::Value::Object(mut object) => {
            if let Some(value) = object.remove("child") {
                return parse_payroll_children_value(value);
            }
            if let Some(value) = object.remove("children") {
                return parse_payroll_children_value(value);
            }
            if object.contains_key("name") || object.contains_key("birth-date") {
                return serde_json::from_value(serde_json::Value::Object(object))
                    .map(|child| vec![child]);
            }
            Ok(Vec::new())
        }
        other => serde_json::from_value(other).map(|child| vec![child]),
    }
}

mod date_format {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;

    pub fn serialize<S>(date: &Date, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let format = time::format_description::parse_borrowed::<1>("[year]-[month]-[day]")
            .expect("valid Kleer date format");
        serializer.serialize_str(&date.format(&format).map_err(serde::ser::Error::custom)?)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Date, D::Error>
    where
        D: Deserializer<'de>,
    {
        let format = time::format_description::parse_borrowed::<1>("[year]-[month]-[day]")
            .expect("valid Kleer date format");
        let value = String::deserialize(deserializer)?;
        Date::parse(&value, &format).map_err(serde::de::Error::custom)
    }
}

mod option_date_format {
    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;

    pub fn serialize<S>(value: &Option<Date>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match value {
            Some(date) => super::date_format::serialize(date, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<Date>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Option::<String>::deserialize(deserializer)?;
        value
            .map(|value| {
                let format = time::format_description::parse_borrowed::<1>("[year]-[month]-[day]")
                    .expect("valid Kleer date format");
                Date::parse(&value, &format).map_err(serde::de::Error::custom)
            })
            .transpose()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KleerIdRef {
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KleerUserMe {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerUserReadable {
    pub id: i64,
    #[serde(default, deserialize_with = "optional_string_from_any")]
    pub foreign_id: Option<String>,
    #[serde(default, deserialize_with = "optional_string_from_any")]
    pub internal_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub email: Option<String>,
    pub active: bool,
    #[serde(default)]
    pub dimension_entry: Option<serde_json::Value>,
    #[serde(default)]
    pub dimensions: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KleerUserList {
    #[serde(default)]
    pub users: Vec<KleerUserReadable>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerActivityReadable {
    pub id: KleerIdRef,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub mandatory_child_when_reporting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerActivityList {
    #[serde(default)]
    pub activity_readables: Vec<KleerActivityReadable>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KleerProjectActivityAssignment {
    pub activity: KleerIdRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KleerProjectUserAssignment {
    pub user: KleerIdRef,
    #[serde(default)]
    pub activities: Vec<KleerProjectActivityAssignment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerClientProjectReadable {
    pub id: KleerIdRef,
    #[serde(default)]
    pub number: String,
    pub name: String,
    pub active: bool,
    #[serde(default)]
    pub all_activities: bool,
    #[serde(default)]
    pub activities: Vec<KleerProjectActivityAssignment>,
    #[serde(default)]
    pub all_users: bool,
    #[serde(default)]
    pub users: Vec<KleerProjectUserAssignment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerClientProjectList {
    #[serde(default)]
    pub client_project_readables: Vec<KleerClientProjectReadable>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum KleerStatusType {
    Open,
    Approved,
    Certified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerEventStatus {
    #[serde(rename = "type")]
    pub status_type: KleerStatusType,
    pub registration_user: Option<KleerIdRef>,
    #[serde(with = "option_date_format", default)]
    pub registration_date: Option<Date>,
    #[serde(with = "option_date_format", default)]
    pub event_date: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerEventReadable {
    pub id: KleerIdRef,
    #[serde(default)]
    pub foreign_id: String,
    pub user: KleerIdRef,
    pub activity: KleerIdRef,
    pub client_project: Option<KleerIdRef>,
    #[serde(default)]
    pub child: Option<String>,
    #[serde(with = "date_format")]
    pub date: Date,
    pub hours: f64,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub internal_comment: Option<String>,
    #[serde(default)]
    pub approved: Option<bool>,
    #[serde(default)]
    pub status: Option<KleerEventStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerEventList {
    #[serde(default)]
    pub event_readables: Vec<KleerEventReadable>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KleerEventRestrictionReadable {
    pub status: KleerEventStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerEventRestrictionList {
    #[serde(default)]
    pub event_restriction_readables: Vec<KleerEventRestrictionReadable>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerEventWritable {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub foreign_id: String,
    pub user: KleerIdRef,
    pub activity: KleerIdRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_project: Option<KleerIdRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child: Option<String>,
    #[serde(with = "date_format")]
    pub date: Date,
    pub hours: f64,
    pub comment: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub internal_comment: Option<String>,
}

/// A user's time over one calendar month, the longest range Kleer locks at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerEventPeriod {
    pub user_id: KleerIdRef,
    #[serde(with = "date_format")]
    pub start_date: Date,
    #[serde(with = "date_format")]
    pub end_date: Date,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KleerSavedId {
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerPayrollChild {
    pub name: String,
    #[serde(with = "option_date_format", default)]
    pub birth_date: Option<Date>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerPayrollUserReadable {
    #[serde(default, deserialize_with = "payroll_children_from_any")]
    pub children: Vec<KleerPayrollChild>,
    /// Comp time (flex) balance in hours after the latest monthly payroll
    /// report. Negative when the employee owes hours.
    #[serde(default)]
    pub comp_time_balance: Option<f64>,
}

/// A monthly payroll report. `year` and `month` are its payout month, which
/// the Kleer UI names it by and which follows the month whose time it covers.
/// `month` is 0-based: January is 0 and December is 11.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerPayrollMonthReport {
    pub year: i32,
    pub month: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerScheduleMetadata {
    #[serde(with = "date_format")]
    pub date: Date,
    pub level_of_employment: f64,
    pub gross_hours: f64,
    pub net_hours: f64,
    pub actual_hours: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KleerScheduleMetadataList {
    #[serde(default)]
    pub payroll_user_schedule_metadatas: Vec<KleerScheduleMetadata>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_event_writable_with_kleer_field_names() {
        let payload = KleerEventWritable {
            foreign_id: String::new(),
            user: KleerIdRef { id: 1 },
            activity: KleerIdRef { id: 2 },
            client_project: Some(KleerIdRef { id: 3 }),
            child: None,
            date: Date::from_calendar_date(2026, time::Month::April, 17).unwrap(),
            hours: 8.0,
            comment: "Worked on migration".to_string(),
            internal_comment: None,
        };

        let json = serde_json::to_string(&payload).unwrap();

        assert!(json.contains("\"client-project\":{\"id\":3}"));
        assert!(json.contains("\"date\":\"2026-04-17\""));
        assert!(!json.contains("foreign-id"));
    }

    #[test]
    fn deserializes_event_list_example_shape() {
        let raw = r#"{
            "event-readables": [
                {
                    "id": { "id": 4494670 },
                    "foreign-id": "",
                    "user": { "id": 31118 },
                    "activity": { "id": 22427 },
                    "client-project": { "id": 322222 },
                    "date": "2020-07-20",
                    "hours": 8,
                    "comment": "External comment",
                    "status": {
                        "type": "OPEN",
                        "registration-user": { "id": 5236 },
                        "registration-date": "2020-07-31"
                    }
                }
            ]
        }"#;

        let parsed: KleerEventList = serde_json::from_str(raw).unwrap();

        assert_eq!(parsed.event_readables.len(), 1);
        assert_eq!(parsed.event_readables[0].id.id, 4_494_670);
        assert_eq!(
            parsed.event_readables[0]
                .status
                .as_ref()
                .unwrap()
                .status_type,
            KleerStatusType::Open
        );
    }

    #[test]
    fn deserializes_user_list_example_shape() {
        let raw = r#"{
            "users": [
                {
                    "id": 31118,
                    "foreign-id": "aad-user-id",
                    "internal-id": 123,
                    "name": "Ada Lovelace",
                    "email": "ada@example.com",
                    "active": true,
                    "dimension-entry": { "id": 1 },
                    "dimensions": {}
                }
            ]
        }"#;

        let parsed: KleerUserList = serde_json::from_str(raw).unwrap();

        assert_eq!(parsed.users.len(), 1);
        assert_eq!(parsed.users[0].id, 31_118);
        assert_eq!(parsed.users[0].foreign_id.as_deref(), Some("aad-user-id"));
        assert_eq!(parsed.users[0].internal_id.as_deref(), Some("123"));
        assert_eq!(parsed.users[0].email.as_deref(), Some("ada@example.com"));
    }

    #[test]
    fn deserializes_payroll_user_children_collection_shapes() {
        let raw = r#"{
            "children": {
                "child": [
                    { "name": "Barn1", "birth-date": "2020-01-01" },
                    { "name": "Barn2", "birth-date": "2022-02-02" }
                ]
            }
        }"#;
        let parsed: KleerPayrollUserReadable = serde_json::from_str(raw).unwrap();

        assert_eq!(parsed.children.len(), 2);
        assert_eq!(parsed.children[0].name, "Barn1");
        assert_eq!(
            parsed.children[0].birth_date,
            Some(Date::from_calendar_date(2020, time::Month::January, 1).unwrap())
        );

        let raw = r#"{
            "children": {
                "children": [
                    { "name": "Barn3", "birth-date": "2023-03-03" }
                ]
            }
        }"#;
        let parsed: KleerPayrollUserReadable = serde_json::from_str(raw).unwrap();
        assert_eq!(parsed.children[0].name, "Barn3");
    }

    #[test]
    fn deserializes_payroll_user_comp_time_balance() {
        let parsed: KleerPayrollUserReadable =
            serde_json::from_str(r#"{ "comp-time-balance": -12.7100 }"#).unwrap();
        assert_eq!(parsed.comp_time_balance, Some(-12.71));

        let parsed: KleerPayrollUserReadable = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed.comp_time_balance, None);
    }

    #[test]
    fn deserializes_payroll_user_children_without_birth_date() {
        let raw = r#"{
            "children": {
                "children": [
                    { "name": "Barn4" }
                ]
            }
        }"#;
        let parsed: KleerPayrollUserReadable = serde_json::from_str(raw).unwrap();

        assert_eq!(parsed.children.len(), 1);
        assert_eq!(parsed.children[0].name, "Barn4");
        assert_eq!(parsed.children[0].birth_date, None);
    }
}
