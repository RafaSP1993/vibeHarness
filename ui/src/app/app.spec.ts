import { TestBed } from '@angular/core/testing';
import { App } from './app';
import { CoreService } from './core/core.service';

async function open(fragment: string): Promise<HTMLElement> {
  location.hash = fragment;
  // A core that never answers.
  const appStatus = () => new Promise(() => undefined);
  TestBed.configureTestingModule({
    providers: [{ provide: CoreService, useValue: new Proxy({}, { get: () => appStatus }) }],
  });
  const fixture = TestBed.createComponent(App);
  await fixture.whenStable();
  return fixture.nativeElement as HTMLElement;
}

describe('App', () => {
  afterEach(() => (location.hash = ''));

  it('shows the main window when the core gives no section', async () => {
    const page = await open('');
    expect(page.querySelector('app-chat')).not.toBeNull();
    expect(page.querySelector('app-protected')).toBeNull();
  });

  it('shows only the section that the core gives', async () => {
    const page = await open('keys');
    expect(page.querySelector('app-chat')).toBeNull();
    expect(page.querySelector('app-protected')?.textContent).toContain('Claves');
  });
});
