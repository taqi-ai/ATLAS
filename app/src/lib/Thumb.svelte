<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { File, FileText, Film, Image, Music } from "@lucide/svelte";
  import { thumbUrl } from "./api";

  let { path, px = 256, fit = "cover" }: { path: string; px?: number; fit?: "cover" | "contain" } = $props();

  let failed = $state("");
  const ext = $derived(path.slice(path.lastIndexOf(".") + 1).toLowerCase());
  const picture = $derived(
    /^(jpe?g|png|gif|bmp|webp|heic|heif|tiff?|raw|cr2|cr3|nef|arw|dng|avif|mp4|mkv|mov|avi|wmv|webm|m4v|3gp|mts|m2ts|mpe?g|pdf)$/.test(ext),
  );
  const Icon = $derived(
    /^(mp4|mkv|mov|avi|wmv|webm|m4v|3gp)$/.test(ext) ? Film
    : /^(jpe?g|png|gif|heic|webp)$/.test(ext) ? Image
    : /^(mp3|flac|wav|m4a|ogg)$/.test(ext) ? Music
    : /^(pdf|docx?|txt|xlsx?|pptx?)$/.test(ext) ? FileText
    : File,
  );
</script>

{#if picture && failed !== path}
  <img
    src={thumbUrl(path, px)}
    alt=""
    loading="lazy"
    decoding="async"
    style:object-fit={fit}
    onerror={() => (failed = path)}
  />
{:else}
  <span
    aria-hidden="true"
    title={failed === path ? "No preview. The file may be only in the cloud, or Windows may lack the codec for it." : undefined}
  ><Icon size={Math.min(28, px / 4)} /></span>
{/if}

<style>
  img,
  span {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    background: var(--sunken);
    color: var(--quiet);
  }
</style>
