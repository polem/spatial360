<script lang="ts">
  import { untrack } from 'svelte'
  import icon from '../../assets/icon.png'
  import * as engine from './engine'
  import type { Input, Issue, JobSpec, Options } from './engine'

  type Role = 'Spatial' | 'HeadLocked' | 'Video'
  type Phase =
    | { kind: 'idle' }
    | { kind: 'encoding'; fraction: number }
    | { kind: 'done'; url: string; name: string; size: number }
    | { kind: 'failed'; message: string }

  const roles: Record<Role, { label: string; empty: string; field: Issue['field'] }> = {
    Spatial: { label: 'Spatial audio', empty: 'Drop an ambisonic WAV here', field: 'spatial' },
    HeadLocked: { label: 'Head-locked stereo', empty: 'Optional · narration or music that stays put when the view turns', field: 'headlocked' },
    Video: { label: 'Video', empty: 'Drop an equirectangular MOV or MP4 here', field: 'video' },
  }

  let options = $state<Options | null>(null)
  let target = $state('yt360-ambix-first')
  let slots = $state<Partial<Record<Role, Input>>>({})
  let layout = $state<string | null>(null)
  let stereo = $state('mono')
  let view = $state({ yaw: 0, pitch: 0, roll: 0 })
  let viewOpen = $state(false)
  let chosenName = $state<string | null>(null)
  let notice = $state<string | null>(null)
  let phase = $state<Phase>({ kind: 'idle' })
  let dragging = $state(false)
  let adding = $state(false)

  engine.options.then((o) => (options = o))

  const targetInfo = $derived(options?.targets.find((t) => t.id === target))
  const hasVideo = $derived(targetInfo?.video ?? true)
  const empty = $derived(!slots.Spatial && !slots.HeadLocked && !slots.Video)
  const locked = $derived(phase.kind === 'encoding')

  /** The job without its output name and initial view, which the name does not depend on. */
  const inputs = $derived.by(() => {
    if (!targetInfo || !slots.Spatial) return null
    if (hasVideo && !slots.Video) return null
    return {
      target,
      spatial: slots.Spatial.path,
      layout,
      headLocked: hasVideo ? (slots.HeadLocked?.path ?? null) : null,
      video: hasVideo ? (slots.Video?.path ?? null) : null,
      stereo,
    }
  })
  const outputName = $derived(inputs ? engine.outputName({ ...inputs, ...view }, chosenName) : null)
  const spec = $derived<JobSpec | null>(inputs && outputName ? { ...inputs, ...view, output: outputName } : null)

  const probeOf = (path: string | null) => (path ? (Object.values(slots).find((s) => s?.path === path)?.probe ?? undefined) : undefined)
  const check = $derived.by(() => {
    if (!spec || !slots.Spatial?.probe) return null
    return engine.check(spec, slots.Spatial.probe, probeOf(spec.headLocked), probeOf(spec.video))
  })

  $effect(() => {
    JSON.stringify(spec)
    untrack(resetResult)
  })

  /** The output lives at the root of ffmpeg's file system, so a typed name keeps only its last part. */
  function fileName(typed: string) {
    return typed.split(/[\\/]/).pop()?.trim() || null
  }

  function issues(field: Issue['field']) {
    return check?.issues.filter((i) => i.field === field) ?? []
  }

  function resetResult() {
    if (phase.kind === 'done') URL.revokeObjectURL(phase.url)
    if (phase.kind !== 'encoding') phase = { kind: 'idle' }
  }

  async function place(role: Role, input: Input | null) {
    const old = slots[role]
    slots[role] = input ?? undefined
    if (old) await engine.remove(old)
  }

  async function addFiles(files: File[]) {
    if (files.length === 0 || locked) return
    adding = true
    try {
      const inputs = await engine.add(files)
      const sorted = engine.sort(inputs)
      const byPath = new Map(inputs.map((i) => [i.path, i]))
      await Promise.all([
        ...sorted.placed.map(({ role, name }) => place(role, byPath.get(name)!)),
        ...sorted.unused.map(({ name }) => engine.remove(byPath.get(name)!)),
      ])
      const lines = [
        sorted.placed.length > 0 ? `Added ${sorted.placed.length} file${sorted.placed.length === 1 ? '' : 's'}.` : null,
        ...sorted.unused.map((u) => `${byPath.get(u.name)!.file.name} not used: ${u.reason}.`),
      ].filter(Boolean)
      notice = sorted.placed.length > 1 || sorted.unused.length > 0 ? lines.join(' ') : null
    } finally {
      adding = false
    }
  }

  async function replace(role: Role, files: FileList | null) {
    if (!files?.[0]) return
    adding = true
    try {
      const [input] = await engine.add([files[0]])
      if (input.probe) {
        await place(role, input)
      } else {
        await engine.remove(input)
        notice = `${input.file.name} not used: not an audio or video file.`
      }
    } finally {
      adding = false
    }
  }

  async function encode() {
    if (!spec || !check?.valid || !check.layout || !slots.Spatial?.probe || locked || adding) return
    resetResult()
    notice = null
    const name = spec.output
    phase = { kind: 'encoding', fraction: 0 }
    try {
      const probes = { spatial: slots.Spatial.probe, headLocked: probeOf(spec.headLocked) }
      const blob = await engine.encode($state.snapshot(spec), check.layout.id, probes, (fraction) => {
        if (phase.kind === 'encoding') phase = { kind: 'encoding', fraction }
      })
      if (phase.kind === 'encoding') phase = { kind: 'done', url: URL.createObjectURL(blob), name, size: blob.size }
    } catch (e) {
      if (phase.kind === 'encoding') phase = { kind: 'failed', message: e instanceof Error ? e.message : String(e) }
    }
  }

  async function cancel() {
    phase = { kind: 'idle' }
    await engine.cancel()
  }

  const status = $derived.by((): { text: string; tone: 'muted' | 'warning' | 'danger' } => {
    if (adding) return { text: 'Reading files…', tone: 'muted' }
    if (!check) return { text: slots.Spatial ? 'Add a video to start' : 'Add spatial audio to start', tone: 'muted' }
    const errors = check.issues.filter((i) => i.severity === 'error').length
    const warnings = check.issues.length - errors
    if (errors) return { text: `${errors} problem${errors === 1 ? '' : 's'} to fix`, tone: 'danger' }
    if (warnings) return { text: `${warnings} warning${warnings === 1 ? '' : 's'}`, tone: 'warning' }
    return { text: 'Ready to encode', tone: 'muted' }
  })

  function onKey(event: KeyboardEvent) {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'e') {
      event.preventDefault()
      encode()
    } else if (event.key === 'Escape' && locked) {
      cancel()
    }
  }
</script>

<svelte:head>
  <link rel="icon" href={icon} />
</svelte:head>

<svelte:window
  onkeydown={onKey}
  ondragover={(e) => {
    e.preventDefault()
    if (!locked) dragging = true
  }}
  ondragleave={(e) => {
    if (!e.relatedTarget) dragging = false
  }}
  ondrop={(e) => {
    e.preventDefault()
    dragging = false
    addFiles([...(e.dataTransfer?.files ?? [])])
  }}
/>

{#snippet issueList(field: Issue['field'])}
  {#each issues(field) as issue, i (i)}
    <p class="px-4 pb-3 text-[13px] {issue.severity === 'error' ? 'text-danger' : 'text-warning'}">
      {issue.severity === 'error' ? '✕' : '⚠'}&ensp;{issue.message[0].toUpperCase() + issue.message.slice(1)}
    </p>
  {/each}
{/snippet}

{#snippet fileRow(role: Role)}
  {@const info = roles[role]}
  {@const slot = slots[role]}
  <div class="flex min-h-14 items-center gap-3 px-4 py-2">
    <div class="min-w-0 flex-1">
      <p class="truncate {slot ? '' : 'text-muted'}">{slot ? slot.file.name : info.label}</p>
      <p class="truncate text-[13px] {slot && !slot.probe ? 'text-danger' : 'text-muted'}">
        {#if slot}
          {slot.probe ? `${info.label} · ${engine.summary(slot.probe)}` : 'Not an audio or video file'}
        {:else}
          {info.empty}
        {/if}
      </p>
    </div>
    {#if slot}
      <button class="icon-button" aria-label="Remove {info.label.toLowerCase()}" disabled={locked} onclick={() => place(role, null)}>✕</button>
    {/if}
    <label class="button {locked ? 'pointer-events-none opacity-50' : ''}">
      Choose…
      <input type="file" class="sr-only" disabled={locked} onchange={(e) => replace(role, e.currentTarget.files)} />
    </label>
  </div>
  {@render issueList(info.field)}
{/snippet}

<div class="flex min-h-dvh flex-col {dragging ? 'ring-4 ring-accent ring-inset' : ''}">
  <header class="mx-auto flex w-full max-w-2xl items-center gap-3 px-5 pt-6 pb-4">
    <img src={icon} alt="" class="size-9" />
    <h1 class="flex-1 text-lg font-semibold">Spatial360</h1>
    <nav class="flex gap-4 text-[13px]">
      <a class="text-accent hover:underline" href="/spatial360/guide.html">Guide</a>
      <a class="text-accent hover:underline" href="https://github.com/polem/spatial360/releases/latest">Desktop app</a>
    </nav>
  </header>

  <main class="mx-auto flex w-full max-w-2xl flex-1 flex-col gap-5 px-5 pb-8 {locked ? 'opacity-60' : ''}">
    {#if notice}
      <div role="status" class="card flex items-start gap-3 px-4 py-3 text-[13px]">
        <p class="flex-1">{notice}</p>
        <button class="icon-button" aria-label="Dismiss" onclick={() => (notice = null)}>✕</button>
      </div>
    {/if}

    <section class="card flex min-h-14 items-center gap-3 px-4">
      <label for="target" class="flex-1">Output format</label>
      <select id="target" class="select" bind:value={target} disabled={locked}>
        {#each options?.targets ?? [] as t (t.id)}
          <option value={t.id}>{t.name}</option>
        {/each}
      </select>
    </section>

    {#if empty}
      <section class="flex flex-1 flex-col items-center justify-center gap-4 rounded-2xl border-2 border-dashed border-line px-6 py-16 text-center">
        <h2 class="text-xl font-semibold">Drop your files here</h2>
        <p class="max-w-sm text-muted">
          {hasVideo
            ? 'An ambisonic WAV and a 360° video, plus a stereo WAV for narration or music if you have one.'
            : 'An ambisonic WAV.'}
        </p>
        <label class="button">
          {adding ? 'Reading files…' : 'Choose Files…'}
          <input type="file" multiple class="sr-only" onchange={(e) => addFiles([...(e.currentTarget.files ?? [])])} />
        </label>
        <p class="max-w-sm text-[13px] text-muted">Everything runs in your browser. Your files stay on this computer.</p>
      </section>
    {:else}
      <section>
        <h2 class="group-title">Audio</h2>
        <div class="card divide-y divide-line">
          <div>{@render fileRow('Spatial')}</div>
          <div>
            <div class="flex min-h-14 items-center gap-3 px-4">
              <label for="layout" class="flex-1">Input layout</label>
              <select id="layout" class="select" bind:value={layout} disabled={locked}>
                <option value={null}>{layout === null && check?.layout ? `Automatic (${check.layout.name})` : 'Automatic'}</option>
                {#each options?.layouts ?? [] as l (l.id)}
                  <option value={l.id}>{l.name}</option>
                {/each}
              </select>
            </div>
            {#if layout === null && (check?.layout?.id === 'ambix-first' || check?.layout?.id === 'ambix-second')}
              <p class="px-4 pb-3 text-[13px] text-muted">Assumed ambiX (ACN/SN3D). Choose FuMa if the file is W-X-Y-Z.</p>
            {/if}
          </div>
          {#if hasVideo}
            <div>{@render fileRow('HeadLocked')}</div>
          {/if}
        </div>
      </section>

      {#if hasVideo}
        <section>
          <h2 class="group-title">Video</h2>
          <div class="card divide-y divide-line">
            <div>{@render fileRow('Video')}</div>
            <div class="flex min-h-14 items-center gap-3 px-4">
              <label for="stereo" class="flex-1">Layout</label>
              <select id="stereo" class="select" bind:value={stereo} disabled={locked}>
                {#each options?.stereoModes ?? [] as mode (mode.id)}
                  <option value={mode.id}>{mode.label}</option>
                {/each}
              </select>
            </div>
            <details bind:open={viewOpen}>
              <summary class="flex min-h-14 cursor-pointer list-none items-center gap-3 px-4">
                <span class="text-muted transition-transform {viewOpen ? 'rotate-90' : ''}" aria-hidden="true">▸</span>
                <span class="flex-1">Initial view</span>
                <span class="text-muted">{engine.viewSummary(view)}</span>
              </summary>
              <div class="flex flex-col gap-2 px-4 pb-4">
                {#each [['yaw', 180], ['pitch', 90], ['roll', 180]] as const as [axis, limit] (axis)}
                  <label class="flex items-center gap-3">
                    <span class="w-12 capitalize">{axis}</span>
                    <input type="range" class="flex-1 accent-accent" min={-limit} max={limit} step="1" bind:value={view[axis]} disabled={locked} />
                    <span class="w-12 text-right tabular-nums">{Math.round(view[axis])}°</span>
                  </label>
                {/each}
              </div>
              {@render issueList('view')}
            </details>
          </div>
        </section>
      {:else}
        <p class="rounded-xl border border-line px-4 py-3 text-[13px] text-muted">
          Video and head-locked stereo are not part of a WAV file. Files you added stay loaded for when you switch back.
        </p>
      {/if}

      <section>
        <h2 class="group-title">Save as</h2>
        <div class="card">
          <div class="flex min-h-14 flex-col justify-center px-4 py-2">
            <label for="name" class="sr-only">File name</label>
            <input
              id="name"
              class="min-w-0 bg-transparent outline-none"
              value={outputName ?? ''}
              placeholder="Named after your files once they are added"
              disabled={locked || !outputName}
              onchange={(e) => (chosenName = fileName(e.currentTarget.value))}
            />
            {#if check?.layout}
              <span class="text-[13px] text-muted">{check.channels}</span>
            {/if}
          </div>
          {@render issueList('output')}
        </div>
      </section>
    {/if}
  </main>

  <p class="mx-auto w-full max-w-2xl px-5 pb-4 text-center text-[12px] text-muted">
    Runs in your browser with <a class="underline" href="https://github.com/ffmpegwasm/ffmpeg.wasm">ffmpeg.wasm</a> (GPL).
    <a class="underline" href="https://github.com/polem/spatial360">Source</a>
  </p>

  <footer class="sticky bottom-0 border-t border-line bg-bar/95 backdrop-blur">
    <div class="mx-auto flex min-h-16 w-full max-w-2xl items-center gap-3 px-5 py-2">
      {#if phase.kind === 'encoding'}
        <div class="flex flex-1 flex-col gap-1.5">
          <span class="text-[13px]">Converting audio · {Math.round(phase.fraction * 100)} %</span>
          <div class="h-1 rounded-full bg-line" role="progressbar" aria-label="Encoding progress" aria-valuenow={Math.round(phase.fraction * 100)}>
            <div class="h-1 rounded-full bg-accent" style="width: {phase.fraction * 100}%"></div>
          </div>
        </div>
        <button class="button" onclick={cancel}>Cancel</button>
      {:else if phase.kind === 'done'}
        <div class="flex min-w-0 flex-1 items-center gap-2">
          <span class="text-success" aria-hidden="true">✓</span>
          <div class="min-w-0">
            <p class="truncate">{phase.name} is ready</p>
            <p class="text-[13px] text-muted">{engine.formatSize(phase.size)}{hasVideo ? ' · spatial metadata checked' : ''}</p>
          </div>
        </div>
        <button class="button max-sm:hidden" onclick={encode}>Encode</button>
        <a class="button-primary" href={phase.url} download={phase.name}>Download</a>
      {:else}
        <p
          class="line-clamp-2 min-w-0 flex-1 text-[13px] {phase.kind === 'failed' || status.tone === 'danger' ? 'text-danger' : status.tone === 'warning' ? 'text-warning' : 'text-muted'}"
          title={phase.kind === 'failed' ? phase.message : undefined}
        >
          {phase.kind === 'failed' ? `Encoding failed: ${phase.message}` : status.text}
        </p>
        <button class="button-primary" disabled={!check?.valid || adding} onclick={encode}>Encode</button>
      {/if}
    </div>
  </footer>
</div>
