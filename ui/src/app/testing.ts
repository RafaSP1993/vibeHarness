import { Type } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { CoreService } from './core/core.service';

/** Shows a component over a simulated core. */
export async function render<T>(
  component: Type<T>,
  core: Partial<CoreService>,
  settle = (fixture: ComponentFixture<T>): Promise<unknown> => fixture.whenStable(),
): Promise<{ page: HTMLElement; fixture: ComponentFixture<T> }> {
  TestBed.configureTestingModule({ providers: [{ provide: CoreService, useValue: core }] });
  const fixture = TestBed.createComponent(component);
  await settle(fixture);
  return { page: fixture.nativeElement as HTMLElement, fixture };
}

export function button(page: HTMLElement, text: string): HTMLButtonElement {
  const found = [...page.querySelectorAll('button')].filter((one) =>
    one.textContent.includes(text),
  );
  if (found.length !== 1) throw new Error(`${found.length} buttons with "${text}"`);
  return found[0];
}

export function field(page: HTMLElement, label: string): HTMLInputElement {
  const found = [...page.querySelectorAll('label')].find((one) => one.textContent.includes(label));
  const input = found && page.querySelector<HTMLInputElement>(`#${found.htmlFor}`);
  if (!input) throw new Error(`no field "${label}"`);
  return input;
}

export const refusal = (code: string) => ({ code, message: 'detail', retryable: false });
