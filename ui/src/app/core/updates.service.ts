import { Injectable, inject } from '@angular/core';
import type { ChatUpdate } from '../generated/ChatUpdate';
import { CoreService } from './core.service';

/** The core stops sending with 200 updates that nobody confirms. */
const CONFIRM_EVERY = 50;

type Listener = (update: ChatUpdate) => void;

/** The only channel with news from the core. */
@Injectable({ providedIn: 'root' })
export class UpdatesService {
  private readonly core = inject(CoreService);
  private readonly listeners = new Set<Listener>();
  private opened: Promise<void> | null = null;
  private read = 0;

  listen(listener: Listener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Waits for the channel, and then chooses the conversations whose text arrives. */
  async watch(instanceIds: string[]): Promise<void> {
    await this.open();
    await this.core.watch(instanceIds);
  }

  async open(): Promise<void> {
    this.opened ??= this.core.openUpdates((update) => this.receive(update));
    try {
      await this.opened;
    } catch (error) {
      this.opened = null;
      throw error;
    }
  }

  private receive(update: ChatUpdate): void {
    for (const listener of [...this.listeners]) listener(update);
    this.read++;
    // If it fails, the next one says the same and more.
    if (this.read % CONFIRM_EVERY === 0) this.core.confirmRead(this.read).catch(() => undefined);
  }
}
