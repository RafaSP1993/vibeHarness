import { Injectable } from '@angular/core';
import { Channel, invoke } from '@tauri-apps/api/core';
import type { AppStatus } from '../generated/AppStatus';
import type { ChatUpdate } from '../generated/ChatUpdate';
import type { Conversation } from '../generated/Conversation';
import type { ConversationPage } from '../generated/ConversationPage';
import type { MessagePage } from '../generated/MessagePage';
import type { ModelChoice } from '../generated/ModelChoice';
import type { PendingApproval } from '../generated/PendingApproval';
import type { ProjectDomains } from '../generated/ProjectDomains';
import type { ProviderKey } from '../generated/ProviderKey';
import type { Section } from '../generated/Section';
import type { SpendingLimits } from '../generated/SpendingLimits';
import type { TodaySpending } from '../generated/TodaySpending';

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
  models(): Promise<ModelChoice[]> {
    return invoke('models_list');
  }
  conversations(cursor: string | null = null): Promise<ConversationPage> {
    return invoke('instances_list', { cursor });
  }
  createConversation(id: string, modelId: string): Promise<Conversation> {
    return invoke('instances_create', { id, modelId });
  }
  messages(instanceId: string, cursor: string | null = null): Promise<MessagePage> {
    return invoke('messages_list', { instanceId, cursor });
  }
  /** The answer is the turn, or `null` if it waits. The reply comes through the updates. */
  sendMessage(id: string, instanceId: string, text: string): Promise<string | null> {
    return invoke('messages_send', { id, instanceId, text });
  }
  stopTurn(turnId: string): Promise<void> {
    return invoke('turns_stop', { turnId });
  }
  retryTurn(turnId: string): Promise<void> {
    return invoke('turns_retry', { turnId });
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
  openPrivacyPanel(): Promise<void> {
    return invoke('privacy_panel_open');
  }
}
