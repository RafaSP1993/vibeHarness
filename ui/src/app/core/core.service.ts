import { Injectable } from '@angular/core';
import { Channel, invoke } from '@tauri-apps/api/core';
import type { AllowedInProject } from '../generated/AllowedInProject';
import type { AppStatus } from '../generated/AppStatus';
import type { BackupsNotice } from '../generated/BackupsNotice';
import type { BackupsState } from '../generated/BackupsState';
import type { ChatUpdate } from '../generated/ChatUpdate';
import type { Conversation } from '../generated/Conversation';
import type { ConversationPage } from '../generated/ConversationPage';
import type { FoundConversation } from '../generated/FoundConversation';
import type { InstructionsVersion } from '../generated/InstructionsVersion';
import type { LocalModels } from '../generated/LocalModels';
import type { MessagePage } from '../generated/MessagePage';
import type { ModelChoice } from '../generated/ModelChoice';
import type { PendingApproval } from '../generated/PendingApproval';
import type { ProjectDomains } from '../generated/ProjectDomains';
import type { ProjectInfo } from '../generated/ProjectInfo';
import type { ProviderKey } from '../generated/ProviderKey';
import type { QuotePlace } from '../generated/QuotePlace';
import type { Section } from '../generated/Section';
import type { SpendingLimits } from '../generated/SpendingLimits';
import type { Statistics } from '../generated/Statistics';
import type { TodaySpending } from '../generated/TodaySpending';
import type { WaitingMessage } from '../generated/WaitingMessage';

export type Choice = 'allow_once' | 'allow_domain' | 'deny';

/** The only place that calls the Rust core. */
@Injectable({ providedIn: 'root' })
export class CoreService {
  // Main window
  appStatus(): Promise<AppStatus> {
    return invoke('app_status');
  }
  openProtected(section: Section): Promise<void> {
    return invoke('protected_open', { section });
  }
  openLink(url: string): Promise<void> {
    return invoke('link_open', { url });
  }
  models(projectId: string): Promise<ModelChoice[]> {
    return invoke('models_list', { projectId });
  }
  /** Between two days like `2026-12-28`, both included. `null` is all the projects. */
  stats(projectId: string | null, from: string, to: string): Promise<Statistics> {
    return invoke('stats_query', { projectId, from, to });
  }
  projects(): Promise<ProjectInfo[]> {
    return invoke('projects_list');
  }
  createProject(id: string, name: string): Promise<ProjectInfo> {
    return invoke('projects_create', { id, name });
  }
  renameProject(id: string, version: number, name: string): Promise<ProjectInfo> {
    return invoke('projects_update', { id, version, name });
  }
  /** `false` if the user says no to the question of the core. */
  deleteProject(id: string): Promise<boolean> {
    return invoke('projects_delete', { id });
  }
  instructions(projectId: string): Promise<InstructionsVersion> {
    return invoke('instructions_get', { projectId });
  }
  saveInstructions(projectId: string, version: number, body: string): Promise<InstructionsVersion> {
    return invoke('instructions_save', { projectId, version, body });
  }
  instructionsHistory(projectId: string): Promise<InstructionsVersion[]> {
    return invoke('instructions_history', { projectId });
  }
  conversations(projectId: string, cursor: string | null = null): Promise<ConversationPage> {
    return invoke('instances_list', { projectId, cursor });
  }
  createConversation(id: string, projectId: string, modelId: string): Promise<Conversation> {
    return invoke('instances_create', { id, projectId, modelId });
  }
  renameConversation(id: string, version: number, title: string): Promise<Conversation> {
    return invoke('instances_update', { id, version, title });
  }
  /** `false` if the user says no to the question of the core. */
  deleteConversation(id: string): Promise<boolean> {
    return invoke('instances_delete', { id });
  }
  search(projectId: string, words: string): Promise<FoundConversation[]> {
    return invoke('instances_search', { projectId, words });
  }
  messages(instanceId: string, cursor: string | null = null): Promise<MessagePage> {
    return invoke('messages_list', { instanceId, cursor });
  }
  /** The answer is the turn, or `null` if it waits. The reply comes through the updates. */
  sendMessage(
    id: string,
    instanceId: string,
    text: string,
    quotes: QuotePlace[] = [],
    modelId: string | null = null,
  ): Promise<string | null> {
    return invoke('messages_send', { id, instanceId, text, quotes, modelId });
  }
  waiting(instanceId: string): Promise<WaitingMessage[]> {
    return invoke('queue_list', { instanceId });
  }
  editWaiting(id: string, version: number, text: string): Promise<void> {
    return invoke('queue_edit', { id, version, text });
  }
  removeWaiting(id: string): Promise<void> {
    return invoke('queue_remove', { id });
  }
  /** Stops the reply, if there is one. */
  sendNow(id: string): Promise<void> {
    return invoke('queue_send_now', { id });
  }
  stopTurn(turnId: string): Promise<void> {
    return invoke('turns_stop', { turnId });
  }
  /** Without a model, the one of the conversation. */
  retryTurn(turnId: string, modelId: string | null): Promise<void> {
    return invoke('turns_retry', { turnId, modelId });
  }
  /** What the user has to do about the copies. */
  backupsNotice(): Promise<BackupsNotice | null> {
    return invoke('backups_notice');
  }
  spendingToday(): Promise<TodaySpending> {
    return invoke('spending_today');
  }
  openUpdates(received: (update: ChatUpdate) => void): Promise<void> {
    return invoke('updates_open', { channel: new Channel(received) });
  }
  watch(instanceIds: string[]): Promise<void> {
    return invoke('updates_watch', { instanceIds });
  }
  /** How many updates have been read since the channel is open. */
  confirmRead(count: number): Promise<void> {
    return invoke('updates_read', { count });
  }

  // Protected window
  approvals(): Promise<PendingApproval[]> {
    return invoke('approvals_list');
  }
  decide(id: string, actionHash: string, choice: Choice): Promise<void> {
    return invoke('approvals_decide', { id, actionHash, choice });
  }
  providerKeys(): Promise<ProviderKey[]> {
    return invoke('provider_keys_list');
  }
  setProviderKey(provider: string, host: string, key: string): Promise<void> {
    return invoke('provider_key_set', { provider, host, key });
  }
  deleteProviderKey(provider: string): Promise<void> {
    return invoke('provider_key_delete', { provider });
  }
  domains(): Promise<ProjectDomains[]> {
    return invoke('domains_list');
  }
  saveDomains(projectId: string, hosts: string[]): Promise<void> {
    return invoke('domains_save', { projectId, hosts });
  }
  budgets(): Promise<SpendingLimits> {
    return invoke('budgets_get');
  }
  saveBudgets(limits: SpendingLimits): Promise<void> {
    return invoke('budgets_save', { limits });
  }
  /** The days without use before a conversation is deleted, or `null` if it never is. */
  retention(): Promise<number | null> {
    return invoke('retention_get');
  }
  saveRetention(days: number | null): Promise<void> {
    return invoke('retention_save', { days });
  }
  /** How many conversations would be deleted now. */
  previewRetention(days: number): Promise<number> {
    return invoke('retention_preview', { days });
  }
  backups(): Promise<BackupsState> {
    return invoke('backups_get');
  }
  createBackup(): Promise<void> {
    return invoke('backups_create');
  }
  /** The core opens the dialog of the system. */
  pickBackupsFolder(): Promise<void> {
    return invoke('backups_folder_pick');
  }
  /** The core asks before, and starts the app again. */
  restoreBackup(name: string, recovery: string | null): Promise<void> {
    return invoke('backups_restore', { name, recovery });
  }
  recoveryKey(): Promise<string> {
    return invoke('backup_key_show');
  }
  recoveryKeySaved(): Promise<void> {
    return invoke('backup_key_saved');
  }
  openPrivacyPanel(provider: string): Promise<void> {
    return invoke('privacy_panel_open', { provider });
  }
  projectProviders(projectId: string): Promise<AllowedInProject> {
    return invoke('project_providers_get', { projectId });
  }
  saveProjectProviders(
    projectId: string,
    version: number,
    allowed: string[],
    fallback: string | null,
  ): Promise<AllowedInProject> {
    return invoke('project_providers_save', { projectId, version, allowed, fallback });
  }
  /** The ones that a new project starts with. */
  defaultProviders(): Promise<string[]> {
    return invoke('default_providers_get');
  }
  saveDefaultProviders(allowed: string[]): Promise<void> {
    return invoke('default_providers_save', { allowed });
  }
  /** The models of this computer: the installed ones and the saved ones. */
  localModels(): Promise<LocalModels> {
    return invoke('local_models_list');
  }
  saveLocalModel(name: string, context: number): Promise<void> {
    return invoke('local_models_save', { name, context });
  }
  removeLocalModel(id: string): Promise<void> {
    return invoke('local_models_remove', { id });
  }
}
