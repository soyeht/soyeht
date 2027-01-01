use super::documents::{changed_event, public_document, require_revision};
use crate::{core::Core, editor::require_person, errors, errors::Result};
use serde_json::Value;
use soyeht_protocol::{
    Actor, FileAuthor, PaneState, Role, ScreenplayElement, TextEdit, TextPosition, TextRange,
    WritingLineVariants, WritingVariant, WritingVariantAddParams, WritingVariantRemoveParams,
    WritingVariantRequestParams, WritingVariantRequestResult, WritingVariantResult,
    WritingVariantSelectParams, event, limits, method,
};
use soyeht_store::{editor::EditorFile, writing::WritingDocumentRecord};
use soyeht_writing::{Screenplay, VariantSet};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const PERSON_ONLY: &str = "Only a person may choose screenplay line variants";

impl Core {
    pub(super) fn writing_variant_request(
        &mut self,
        connection: &str,
        params: &Value,
    ) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::WRITING_VARIANT_REQUEST, params)?
        {
            return Ok(result);
        }
        let request: WritingVariantRequestParams = parameters(params, "variant request")?;
        let author = self.file_author(connection)?;
        require_person(&author, PERSON_ONLY)?;
        let (file, record, screenplay, line) =
            self.variant_context(&request.file_id, &request.base_revision, &request.line_id)?;
        let source = file.draft_text.as_deref().unwrap_or(&file.disk_text);
        ensure_can_add_variant(&screenplay.elements, source, &record, &line, author)?;
        let request_id = Uuid::new_v4().to_string();
        if !self.variant_agent_is_live(&request.agent_pane_id, &file.workspace_id)? {
            return self.finish_variant_request(connection, params, request_id, false);
        }
        let prompt = variant_prompt(&request, &line.text)?;
        let mut state = self.agent_state(&request.agent_pane_id)?;
        state.enqueue_feedback(
            format!("task-feedback:writing-variant:{request_id}"),
            prompt,
            self.timestamp(),
        )?;
        let result = variant_request_result(request_id, true)?;
        let pane = self
            .panes
            .get(&request.agent_pane_id)
            .ok_or_else(|| errors::not_found("Variant agent pane is unavailable"))?
            .stored
            .clone();
        let events = vec![crate::agents::methods::queued(
            &request.agent_pane_id,
            &state,
            self.now_ms(),
            None,
        )?];
        Ok(self
            .commit_agent(
                pane,
                state,
                crate::agents::Changes {
                    events,
                    ..crate::agents::Changes::default()
                },
                Some((connection, method::WRITING_VARIANT_REQUEST, params)),
                result,
            )?
            .result)
    }

    pub(super) fn writing_variant_add(
        &mut self,
        connection: &str,
        params: &Value,
    ) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::WRITING_VARIANT_ADD, params)?
        {
            return Ok(result);
        }
        let request: WritingVariantAddParams = parameters(params, "variant add")?;
        let author = self.file_author(connection)?;
        require_agent(&author)?;
        let (file, mut record, screenplay, line) =
            self.variant_context(&request.file_id, &request.base_revision, &request.line_id)?;
        authorize_agent_workspace(self, &author, &file.workspace_id)?;
        let source = file.draft_text.as_deref().unwrap_or(&file.disk_text);
        let mut variants = take_or_create_variants(
            &screenplay.elements,
            source,
            &mut record,
            &line,
            writer_author(),
        )?;
        variants.add(WritingVariant {
            variant_id: Uuid::new_v4().to_string(),
            text: request.text,
            author: author.clone(),
        })?;
        save_variant_sidecar(
            self,
            MutationContext {
                connection,
                method: method::WRITING_VARIANT_ADD,
                params,
            },
            VariantPersistence {
                file,
                record,
                variants,
                author,
            },
        )
    }

    pub(super) fn writing_variant_select(
        &mut self,
        connection: &str,
        params: &Value,
    ) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::WRITING_VARIANT_SELECT, params)?
        {
            return Ok(result);
        }
        let request: WritingVariantSelectParams = parameters(params, "variant select")?;
        let author = self.file_author(connection)?;
        require_person(&author, PERSON_ONLY)?;
        let (file, mut record, screenplay, line) =
            self.variant_context(&request.file_id, &request.base_revision, &request.line_id)?;
        let source = file.draft_text.as_deref().unwrap_or(&file.disk_text);
        let mut variants =
            take_attached_variants(&screenplay.elements, source, &mut record, &line)?;
        let selected = variants.select(&request.variant_id)?.to_owned();
        self.persist_variant_choice(
            MutationContext {
                connection,
                method: method::WRITING_VARIANT_SELECT,
                params,
            },
            VariantChoicePersistence {
                file,
                record,
                line,
                variants,
                selected,
                author,
            },
        )
    }

    pub(super) fn writing_variant_remove(
        &mut self,
        connection: &str,
        params: &Value,
    ) -> Result<Value> {
        if let Some(result) =
            self.repeated_mutation(connection, method::WRITING_VARIANT_REMOVE, params)?
        {
            return Ok(result);
        }
        let request: WritingVariantRemoveParams = parameters(params, "variant remove")?;
        let author = self.file_author(connection)?;
        require_person(&author, PERSON_ONLY)?;
        let (file, mut record, screenplay) =
            self.screenplay_context(&request.file_id, &request.base_revision)?;
        let source = file.draft_text.as_deref().unwrap_or(&file.disk_text);
        let reconciled = apply_reconciled(&screenplay.elements, source, &mut record);
        let entry = reconciled
            .into_iter()
            .find(|item| item.variants.line_id == request.line_id)
            .ok_or_else(|| errors::Error::Writing(soyeht_writing::Error::VariantNotFound))?;
        let mutation = MutationContext {
            connection,
            method: method::WRITING_VARIANT_REMOVE,
            params,
        };
        if entry.attached {
            let line = variant_line(&screenplay, source, &request.line_id)?;
            let mut variants = restore_attached(entry.variants, &line)?;
            let selected = variants.remove(&request.variant_id)?.to_owned();
            return self.persist_variant_choice(
                mutation,
                VariantChoicePersistence {
                    file,
                    record,
                    line,
                    variants,
                    selected,
                    author,
                },
            );
        }
        remove_detached_variant(
            self,
            mutation,
            file,
            record,
            entry.variants,
            &request.variant_id,
            author,
        )
    }

    fn persist_variant_choice(
        &mut self,
        mutation: MutationContext<'_>,
        persistence: VariantChoicePersistence,
    ) -> Result<Value> {
        let edit = line_edit(
            persistence.line.number,
            &persistence.line.text,
            persistence.selected,
        )?;
        let prepared = self.editor.prepare_edit(
            &persistence.file.file_id,
            persistence.file.revision,
            edit.as_slice(),
            persistence.author.clone(),
            self.now_ms(),
        )?;
        let next_file = prepared.file.clone();
        let next_record = advanced_record(
            persistence.record,
            Some(&persistence.variants),
            self.now_ms(),
        )?;
        let result = variant_result(&next_file, &next_record, persistence.variants.public())?;
        let event = changed_event(&next_file, &next_record)?;
        let expected = next_record.sidecar_revision.saturating_sub(1);
        let committed = self.mutate(
            mutation.connection,
            mutation.method,
            mutation.params,
            |change| {
                change.save_editor_file(&next_file)?;
                change.advance_writing_sidecar(
                    expected,
                    &next_record,
                    &persistence.author,
                    next_record.updated_ms,
                )?;
                Ok((result, vec![(event::WRITING_CHANGED.into(), event)]))
            },
        )?;
        self.editor.commit_edit(prepared);
        self.track_language_file(&next_file);
        Ok(committed.result)
    }

    fn finish_variant_request(
        &mut self,
        connection: &str,
        params: &Value,
        request_id: String,
        delivered: bool,
    ) -> Result<Value> {
        let result = variant_request_result(request_id, delivered)?;
        Ok(self
            .mutate(connection, method::WRITING_VARIANT_REQUEST, params, |_| {
                Ok((result, Vec::new()))
            })?
            .result)
    }

    fn screenplay_context(
        &self,
        file_id: &str,
        revision: &str,
    ) -> Result<(EditorFile, WritingDocumentRecord, Screenplay)> {
        let file = self.editor.stored(file_id)?.clone();
        require_revision(revision, file.revision)?;
        let record = self.writing_record(file_id)?;
        if record.kind != soyeht_protocol::WritingKind::Screenplay {
            return Err(errors::writing_kind_refused(
                "Line variants are available only in screenplay documents",
            ));
        }
        let source = file.draft_text.as_deref().unwrap_or(&file.disk_text);
        let screenplay = soyeht_writing::parse_screenplay(source)?;
        Ok((file, record, screenplay))
    }

    fn variant_context(
        &self,
        file_id: &str,
        revision: &str,
        line_id: &str,
    ) -> Result<(EditorFile, WritingDocumentRecord, Screenplay, VariantLine)> {
        let (file, record, screenplay) = self.screenplay_context(file_id, revision)?;
        let source = file.draft_text.as_deref().unwrap_or(&file.disk_text);
        let line = variant_line(&screenplay, source, line_id)?;
        Ok((file, record, screenplay, line))
    }

    fn variant_agent_is_live(&self, pane_id: &str, workspace_id: &str) -> Result<bool> {
        let Some(pane) = self.panes.get(pane_id) else {
            return Ok(false);
        };
        if pane.stored.pane.workspace_id != workspace_id {
            return Err(errors::unauthorized(
                "Variant agent belongs to another workspace",
            ));
        }
        Ok(self.agents.has(pane_id)
            && !pane.stored.closed
            && pane.stored.pane.state != PaneState::Dead)
    }
}

pub(super) fn visible_variants(
    elements: &[ScreenplayElement],
    source: &str,
    stored: &[WritingLineVariants],
) -> Vec<WritingLineVariants> {
    reconcile_variants(elements, source, stored)
        .into_iter()
        .map(|entry| entry.variants)
        .collect()
}

struct ReconciledVariants {
    variants: WritingLineVariants,
    attached: bool,
}

#[derive(Clone)]
struct VariantLine {
    id: String,
    number: u32,
    text: String,
}

struct MutationContext<'a> {
    connection: &'a str,
    method: &'a str,
    params: &'a Value,
}

struct VariantPersistence {
    file: EditorFile,
    record: WritingDocumentRecord,
    variants: VariantSet,
    author: FileAuthor,
}

struct VariantChoicePersistence {
    file: EditorFile,
    record: WritingDocumentRecord,
    line: VariantLine,
    variants: VariantSet,
    selected: String,
    author: FileAuthor,
}

fn reconcile_variants(
    elements: &[ScreenplayElement],
    source: &str,
    stored: &[WritingLineVariants],
) -> Vec<ReconciledVariants> {
    let lines: Vec<&str> = source
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let element_lines: Vec<(u32, &str)> = elements
        .iter()
        .filter_map(|el| {
            lines
                .get(el.start_line as usize)
                .map(|text| (el.start_line, *text))
        })
        .collect();
    let mut occupied: HashSet<u32> = HashSet::new();
    let mut anchored: Vec<Option<u32>> = vec![None; stored.len()];
    for (index, item) in stored.iter().enumerate() {
        let Some((_, text)) = element_lines.iter().find(|(line, _)| *line == item.line) else {
            continue;
        };
        let matched = if *text == selected_text(item) {
            Some(item.selected_index)
        } else {
            item.alternates
                .iter()
                .position(|variant| variant.text == *text)
                .and_then(|pos| u32::try_from(pos).ok())
        };
        if let Some(selected_index) = matched {
            occupied.insert(item.line);
            anchored[index] = Some(selected_index);
        }
    }
    let mut unique_target: Vec<Option<u32>> = vec![None; stored.len()];
    let mut target_counts: HashMap<u32, usize> = HashMap::new();
    for (index, item) in stored.iter().enumerate() {
        if anchored[index].is_some() {
            continue;
        }
        let selected = selected_text(item);
        let mut matches = element_lines
            .iter()
            .filter(|(_, text)| *text == selected)
            .map(|(line, _)| *line);
        if let (Some(first), None) = (matches.next(), matches.next())
            && !occupied.contains(&first)
        {
            unique_target[index] = Some(first);
            *target_counts.entry(first).or_insert(0) += 1;
        }
    }
    let mut reconciled = Vec::with_capacity(stored.len());
    for (index, item) in stored.iter().enumerate() {
        if let Some(selected_index) = anchored[index] {
            reconciled.push(ReconciledVariants {
                variants: with_line(item, item.line, selected_index),
                attached: true,
            });
        } else if let Some(target) =
            unique_target[index].filter(|target| target_counts.get(target) == Some(&1))
        {
            reconciled.push(ReconciledVariants {
                variants: with_line(item, target, item.selected_index),
                attached: true,
            });
        } else {
            reconciled.push(ReconciledVariants {
                variants: item.clone(),
                attached: false,
            });
        }
    }
    let attached_ids: HashSet<String> = reconciled
        .iter()
        .filter(|entry| entry.attached)
        .map(|entry| entry.variants.line_id.clone())
        .collect();
    reconciled.retain(|entry| entry.attached || !attached_ids.contains(&entry.variants.line_id));
    reconciled.sort_by_key(|entry| entry.variants.line);
    reconciled
}

fn selected_text(variants: &WritingLineVariants) -> &str {
    variants
        .alternates
        .get(variants.selected_index as usize)
        .map_or("", |variant| variant.text.as_str())
}

fn with_line(v: &WritingLineVariants, line: u32, selected: u32) -> WritingLineVariants {
    let mut updated = v.clone();
    updated.line = line;
    updated.line_id = format!("element-{line}");
    updated.selected_index = selected;
    updated
}

fn apply_reconciled(
    elements: &[ScreenplayElement],
    source: &str,
    record: &mut WritingDocumentRecord,
) -> Vec<ReconciledVariants> {
    let reconciled = reconcile_variants(elements, source, &record.sidecar.line_variants);
    record.sidecar.line_variants = reconciled
        .iter()
        .map(|entry| entry.variants.clone())
        .collect();
    reconciled
}

fn ensure_can_add_variant(
    elements: &[ScreenplayElement],
    source: &str,
    record: &WritingDocumentRecord,
    line: &VariantLine,
    author: FileAuthor,
) -> Result<()> {
    let reconciled = reconcile_variants(elements, source, &record.sidecar.line_variants);
    if let Some(entry) = reconciled
        .iter()
        .find(|entry| entry.attached && entry.variants.line_id == line.id)
    {
        let variants = restore_attached(entry.variants.clone(), line)?;
        if variants.public().alternates.len() >= limits::WRITING_VARIANTS_PER_LINE {
            return Err(errors::Error::Writing(soyeht_writing::Error::VariantLimit));
        }
        return Ok(());
    }
    validate_canonical(&line.id, line.number, &line.text, author)?;
    let remaining = reconciled
        .iter()
        .filter(|entry| entry.variants.line_id != line.id)
        .count();
    if remaining >= limits::WRITING_ELEMENTS {
        return Err(errors::Error::Writing(soyeht_writing::Error::ElementLimit));
    }
    Ok(())
}

fn remove_detached_variant(
    core: &mut Core,
    mutation: MutationContext<'_>,
    file: EditorFile,
    mut record: WritingDocumentRecord,
    stored: WritingLineVariants,
    variant_id: &str,
    author: FileAuthor,
) -> Result<Value> {
    let mut variants = VariantSet::restore(stored)?;
    let public = variants.public();
    if public.alternates.len() <= 1 {
        if public
            .alternates
            .first()
            .is_none_or(|variant| variant.variant_id != variant_id)
        {
            return Err(errors::Error::Writing(
                soyeht_writing::Error::VariantNotFound,
            ));
        }
        record
            .sidecar
            .line_variants
            .retain(|item| item.line_id != public.line_id);
        let next = advanced_record(record, None, core.now_ms())?;
        return commit_sidecar_only(core, mutation, file, next, public, author);
    }
    variants.remove(variant_id)?;
    save_variant_sidecar(
        core,
        mutation,
        VariantPersistence {
            file,
            record,
            variants,
            author,
        },
    )
}

fn save_variant_sidecar(
    core: &mut Core,
    mutation: MutationContext<'_>,
    persistence: VariantPersistence,
) -> Result<Value> {
    let public = persistence.variants.public();
    let next = advanced_record(
        persistence.record,
        Some(&persistence.variants),
        core.now_ms(),
    )?;
    commit_sidecar_only(
        core,
        mutation,
        persistence.file,
        next,
        public,
        persistence.author,
    )
}

fn commit_sidecar_only(
    core: &mut Core,
    mutation: MutationContext<'_>,
    file: EditorFile,
    next: WritingDocumentRecord,
    public: WritingLineVariants,
    author: FileAuthor,
) -> Result<Value> {
    let result = variant_result(&file, &next, public)?;
    let event = changed_event(&file, &next)?;
    let expected = next.sidecar_revision.saturating_sub(1);
    Ok(core
        .mutate(
            mutation.connection,
            mutation.method,
            mutation.params,
            |change| {
                change.advance_writing_sidecar(expected, &next, &author, next.updated_ms)?;
                Ok((result, vec![(event::WRITING_CHANGED.into(), event)]))
            },
        )?
        .result)
}

fn advanced_record(
    mut record: WritingDocumentRecord,
    variants: Option<&VariantSet>,
    now_ms: i64,
) -> Result<WritingDocumentRecord> {
    if let Some(variants) = variants {
        let public = variants.public();
        record
            .sidecar
            .line_variants
            .retain(|item| item.line_id != public.line_id);
        record.sidecar.line_variants.push(public);
    }
    record.sidecar.line_variants.sort_by_key(|item| item.line);
    record.sidecar_revision = record
        .sidecar_revision
        .checked_add(1)
        .ok_or_else(|| errors::internal("Writing sidecar revision exhausted"))?;
    record.updated_ms = now_ms;
    Ok(record)
}

fn take_or_create_variants(
    elements: &[ScreenplayElement],
    source: &str,
    record: &mut WritingDocumentRecord,
    line: &VariantLine,
    author: FileAuthor,
) -> Result<VariantSet> {
    let reconciled = apply_reconciled(elements, source, record);
    if let Some(entry) = reconciled
        .into_iter()
        .find(|entry| entry.attached && entry.variants.line_id == line.id)
    {
        return restore_attached(entry.variants, line);
    }
    let remaining = record
        .sidecar
        .line_variants
        .iter()
        .filter(|item| item.line_id != line.id)
        .count();
    if remaining >= limits::WRITING_ELEMENTS {
        return Err(errors::Error::Writing(soyeht_writing::Error::ElementLimit));
    }
    VariantSet::new(
        line.id.clone(),
        line.number,
        line.text.clone(),
        author,
        Uuid::new_v4().to_string(),
    )
    .map_err(Into::into)
}

fn take_attached_variants(
    elements: &[ScreenplayElement],
    source: &str,
    record: &mut WritingDocumentRecord,
    line: &VariantLine,
) -> Result<VariantSet> {
    let reconciled = apply_reconciled(elements, source, record);
    let entry = reconciled
        .into_iter()
        .find(|entry| entry.variants.line_id == line.id)
        .ok_or_else(|| errors::Error::Writing(soyeht_writing::Error::VariantNotFound))?;
    if !entry.attached {
        return Err(errors::stale_version(
            "Screenplay line changed outside its variant set",
        ));
    }
    restore_attached(entry.variants, line)
}

fn restore_attached(stored: WritingLineVariants, line: &VariantLine) -> Result<VariantSet> {
    let variants = VariantSet::restore(stored)?;
    if variants.public().line != line.number || variants.selected() != line.text {
        return Err(errors::stale_version(
            "Screenplay line changed outside its variant set",
        ));
    }
    Ok(variants)
}

fn variant_line(screenplay: &Screenplay, source: &str, line_id: &str) -> Result<VariantLine> {
    let element = screenplay
        .elements
        .iter()
        .find(|element| element.element_id == line_id)
        .ok_or_else(|| errors::Error::Writing(soyeht_writing::Error::VariantNotFound))?;
    let raw = source
        .split('\n')
        .nth(element.start_line as usize)
        .ok_or_else(|| errors::Error::Writing(soyeht_writing::Error::VariantNotFound))?;
    let text = raw.strip_suffix('\r').unwrap_or(raw);
    Ok(VariantLine {
        id: line_id.to_owned(),
        number: element.start_line,
        text: text.to_owned(),
    })
}

fn validate_canonical(line_id: &str, line: u32, text: &str, author: FileAuthor) -> Result<()> {
    VariantSet::new(
        line_id.into(),
        line,
        text.into(),
        author,
        "canonical".into(),
    )?;
    Ok(())
}

fn line_edit(line: u32, current: &str, selected: String) -> Result<Vec<TextEdit>> {
    if current == selected {
        return Ok(Vec::new());
    }
    let column = u32::try_from(current.encode_utf16().count())
        .map_err(|_| errors::invalid("Screenplay line exceeds the position limit"))?;
    Ok(vec![TextEdit {
        range: TextRange {
            start: TextPosition { line, column: 0 },
            end: TextPosition { line, column },
        },
        text: selected,
    }])
}

fn variant_prompt(request: &WritingVariantRequestParams, line: &str) -> Result<String> {
    let instruction = request
        .instruction
        .as_deref()
        .unwrap_or("Write one distinct alternate take that preserves the scene intent.");
    let prompt = format!(
        "Create one screenplay line variant. File: {}. Line: {}. Revision: {}. Current line: {}. Instruction: {}. Read writing_structure if context is needed, then call writing_variant_add with the file, line, revision, and alternate text. Do not select the variant; the writer chooses.",
        request.file_id, request.line_id, request.base_revision, line, instruction
    );
    if prompt.len() > soyeht_protocol::limits::PROMPT_BYTES {
        return Err(errors::invalid("Variant request exceeds the prompt limit"));
    }
    Ok(prompt)
}

fn require_agent(author: &FileAuthor) -> Result<()> {
    if !matches!(author.actor.role, Role::Agent | Role::Chief) {
        return Err(errors::forbidden_role(
            "Only a bound agent may add screenplay line variants",
        ));
    }
    Ok(())
}

pub(super) fn authorize_agent_workspace(
    core: &Core,
    author: &FileAuthor,
    workspace_id: &str,
) -> Result<()> {
    if matches!(author.actor.role, Role::HumanLocal | Role::HumanDevice) {
        return Ok(());
    }
    let pane_id = author
        .actor
        .pane_id
        .as_deref()
        .ok_or_else(|| errors::unauthorized("Variant agent pane is unavailable"))?;
    let pane = core
        .panes
        .get(pane_id)
        .ok_or_else(|| errors::unauthorized("Variant agent pane is unavailable"))?;
    if pane.stored.pane.workspace_id != workspace_id {
        return Err(errors::unauthorized(
            "Variant agent belongs to another workspace",
        ));
    }
    Ok(())
}

fn writer_author() -> FileAuthor {
    FileAuthor {
        actor: Actor {
            role: Role::HumanLocal,
            client: "writer".into(),
            device_id: None,
            pane_id: None,
        },
        name: "you".into(),
    }
}

fn variant_request_result(request_id: String, delivered: bool) -> Result<Value> {
    serde_json::to_value(WritingVariantRequestResult {
        request_id,
        delivered,
    })
    .map_err(|_| errors::internal("Variant request result cannot be encoded"))
}

fn variant_result(
    file: &EditorFile,
    record: &WritingDocumentRecord,
    variants: WritingLineVariants,
) -> Result<Value> {
    serde_json::to_value(WritingVariantResult {
        document: public_document(file, record)?,
        variants,
    })
    .map_err(|_| errors::internal("Variant result cannot be encoded"))
}

fn parameters<T: serde::de::DeserializeOwned>(params: &Value, name: &str) -> Result<T> {
    serde_json::from_value(params.clone())
        .map_err(|_| errors::invalid(format!("Invalid writing {name} parameters")))
}
