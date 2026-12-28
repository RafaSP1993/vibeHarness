import { Injectable } from '@angular/core';
import { invoke } from '@tauri-apps/api/core';
import type { AppStatus } from '../generated/AppStatus';
import type { PendingApproval } from '../generated/PendingApproval';
import type { ProjectDomains } from '../generated/ProjectDomains';
import type { ProviderKey } from '../generated/ProviderKey';
import type { Section } from '../generated/Section';
import type { SpendingLimits } from '../generated/SpendingLimits';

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
