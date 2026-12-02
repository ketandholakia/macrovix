import { invoke } from "@tauri-apps/api/core";
import type {
  FormResolveEventsRequest,
  FormResolveEventsResult,
  FormValidateRequest,
  FormValidateResult,
  WorkflowSimulateRequest,
  WorkflowSimulateResult,
  WorkflowValidateRequest,
  WorkflowValidateResult,
} from "../../../packages/protocol/src/visual.generated";

export async function invokeFormValidate(request: FormValidateRequest): Promise<FormValidateResult> {
  return invoke<FormValidateResult>("form_validate", { request });
}

export async function invokeFormResolveEvents(request: FormResolveEventsRequest): Promise<FormResolveEventsResult> {
  return invoke<FormResolveEventsResult>("form_resolve_events", { request });
}

export async function invokeWorkflowValidate(request: WorkflowValidateRequest): Promise<WorkflowValidateResult> {
  return invoke<WorkflowValidateResult>("workflow_validate", { request });
}

export async function invokeWorkflowSimulate(request: WorkflowSimulateRequest): Promise<WorkflowSimulateResult> {
  return invoke<WorkflowSimulateResult>("workflow_simulate", { request });
}
