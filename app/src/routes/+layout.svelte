<script lang="ts">
  import { onMount } from 'svelte';
  import '@fontsource/inter/400.css';
  import '@fontsource/inter/500.css';
  import '@fontsource/inter/600.css';
  import '@fontsource/inter/700.css';
  import '@fontsource/ibm-plex-sans-arabic/400.css';
  import '@fontsource/ibm-plex-sans-arabic/500.css';
  import '@fontsource/ibm-plex-sans-arabic/600.css';
  import '@fontsource/ibm-plex-sans-arabic/700.css';
  import '@fontsource/jetbrains-mono/400.css';
  import '@fontsource/jetbrains-mono/500.css';
  import '@fontsource/jetbrains-mono/600.css';
  import '../lib/tokens.css';
  import { locale, dir } from '../lib/i18n';

  onMount(() => {
    const unsubLocale = locale.subscribe((lang) => {
      document.documentElement.lang = lang;
    });
    const unsubDir = dir.subscribe((direction) => {
      document.documentElement.dir = direction;
    });

    return () => {
      unsubLocale();
      unsubDir();
    };
  });
</script>

<slot />

<style>
  :global(html[dir='ltr']) {
    --font-sans: 'Inter', 'IBM Plex Sans Arabic', -apple-system, BlinkMacSystemFont, 'Segoe UI',
      system-ui, sans-serif;
  }

  :global(html[dir='rtl']) {
    --font-sans: 'IBM Plex Sans Arabic', 'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI',
      system-ui, sans-serif;
  }

  /* Prevent positive/negative letter-spacing from breaking Arabic cursive glyph joining in RTL */
  :global(html[dir='rtl'] *),
  :global(html[dir='rtl'] *::before),
  :global(html[dir='rtl'] *::after) {
    letter-spacing: 0 !important;
  }

  /* Keep technical numeric readouts (dB, dBFS, Hz, ms, %) cleanly LTR-isolated inside RTL layouts */
  :global(html[dir='rtl'] .tabular-nums),
  :global(html[dir='rtl'] [data-tabular]),
  :global(html[dir='rtl'] input[type='number']),
  :global(html[dir='rtl'] code) {
    direction: ltr;
    unicode-bidi: isolate;
  }
</style>
