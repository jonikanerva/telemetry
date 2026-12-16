import { describe, expect, it } from 'vitest';
import appCss from './app.css?raw';

describe('motion', () => {
  it('disables interaction transitions, animations and smooth scrolling globally when requested', () => {
    const css = appCss.replace(/\s/g, '');
    const media = css.split('@media(prefers-reduced-motion:reduce)')[1];
    expect(media).toContain(
      '*,*::before,*::after{transition:none!important;animation:none!important;scroll-behavior:auto!important',
    );
  });
});
