import { FFFSType, FFmpeg } from '@ffmpeg/ffmpeg'
import coreURL from '@ffmpeg/core?url'
import wasmURL from '@ffmpeg/core/wasm?url'
import init, * as core from './wasm/spatial360_web'

/** `output` is a bare file name: ffmpeg writes it at the root of its file system. */
export interface JobSpec {
  target: string
  spatial: string
  layout: string | null
  headLocked: string | null
  video: string | null
  stereo: string
  yaw: number
  pitch: number
  roll: number
  output: string
}

export interface Layout {
  id: string
  name: string
}

export interface Options {
  targets: { id: string; name: string; video: boolean }[]
  layouts: Layout[]
  stereoModes: { id: string; label: string }[]
}

export interface Issue {
  severity: 'error' | 'warning'
  field: 'spatial' | 'headlocked' | 'video' | 'view' | 'output'
  message: string
}

export interface Check {
  layout: Layout | null
  valid: boolean
  /** The written channels, e.g. `6 channels: 4 spatial + 2 head-locked`. */
  channels: string
  issues: Issue[]
}

export interface Input {
  file: File
  /** Where ffmpeg sees the file. */
  path: string
  /** ffprobe's JSON, or null when ffprobe cannot read the file. */
  probe: string | null
}

export const ready = init()
export const options = ready.then(() => JSON.parse(core.options()) as Options)

let ffmpeg: FFmpeg
/** Settles once the worker is up and every input is mounted. */
let loaded: Promise<unknown>
let next = 0
/** Moves on with each cancel, so a running encode sees it was cancelled. */
let generation = 0

function start() {
  ffmpeg = new FFmpeg()
  loaded = (async () => {
    await ffmpeg.load({ coreURL, wasmURL })
    await ffmpeg.createDir('/in')
    await Promise.all([...mounted].map(([dir, file]) => mount(dir, file)))
  })()
}
const mounted = new Map<string, File>()
start()

const text = (data: Uint8Array | string) => (typeof data === 'string' ? data : new TextDecoder().decode(data))

async function mount(dir: string, file: File) {
  await ffmpeg.createDir(dir)
  await ffmpeg.mount(FFFSType.WORKERFS, { files: [file] }, dir)
}

async function probe(path: string): Promise<string | null> {
  const out = `/probe-${next++}.json`
  // ffmpeg.wasm's ffprobe returns -1 even when it succeeds, so its output decides.
  await ffmpeg.ffprobe([...core.ffprobeArgs(), path, '-o', out])
  try {
    const json = text(await ffmpeg.readFile(out))
    return core.isMedia(json) ? json : null
  } catch {
    return null
  } finally {
    await ffmpeg.deleteFile(out).catch(() => {})
  }
}

/** Inputs are mounted, not copied: ffmpeg reads them from disk as it goes. */
export async function add(files: File[]): Promise<Input[]> {
  await loaded
  return Promise.all(
    files.map(async (file) => {
      const dir = `/in/${next++}`
      await mount(dir, file)
      mounted.set(dir, file)
      const path = `${dir}/${file.name}`
      return { file, path, probe: await probe(path) }
    }),
  )
}

export async function remove(input: Input) {
  await loaded
  const dir = input.path.slice(0, input.path.lastIndexOf('/'))
  mounted.delete(dir)
  await ffmpeg.unmount(dir)
  await ffmpeg.deleteDir(dir)
}

export const summary = (probe: string) => core.summary(probe)
export const viewSummary = (view: { yaw: number; pitch: number; roll: number }) => core.viewSummary(view.yaw, view.pitch, view.roll)
export const formatSize = (bytes: number) => core.formatSize(bytes)
export const sort = (inputs: Input[]) =>
  JSON.parse(core.sort(JSON.stringify(inputs.map(({ path, probe }) => ({ name: path, probe }))))) as {
    placed: { role: 'Spatial' | 'HeadLocked' | 'Video'; name: string }[]
    unused: { name: string; reason: string }[]
  }
export const check = (job: JobSpec, spatial: string, headLocked?: string, video?: string) =>
  JSON.parse(core.check(JSON.stringify(job), spatial, headLocked, video)) as Check
/** `typed` gets the target's extension; without it the name comes from the inputs. */
export const outputName = (job: Omit<JobSpec, 'output'>, typed: string | null) => core.outputName(JSON.stringify(job), typed ?? undefined) ?? null

/** Stops an encode: the worker is replaced and the inputs mounted again. */
export async function cancel() {
  generation++
  ffmpeg.terminate()
  start()
  await loaded
}

/** The WAV bytes of the input at `path`: the file itself when wasm reads it, else ffmpeg's conversion. */
async function wavBytes(path: string): Promise<Uint8Array> {
  const file = mounted.get(path.slice(0, path.lastIndexOf('/')))
  const bytes = file && new Uint8Array(await file.arrayBuffer())
  if (bytes && core.readsWav(bytes)) return bytes
  const wav = `/converted-${next++}.wav`
  const code = await ffmpeg.exec(core.toWavArgs(path, wav))
  if (code !== 0) throw new Error(`ffmpeg could not read ${path} (code ${code})`)
  const converted = (await ffmpeg.readFile(wav)) as Uint8Array
  await ffmpeg.deleteFile(wav)
  return converted
}

export async function encode(job: JobSpec, layout: string, onProgress: (fraction: number) => void): Promise<Blob> {
  await loaded
  const output = `/${job.output}`
  const spec = JSON.stringify({ ...job, output })
  const run = generation
  const headLocked = job.headLocked ? await wavBytes(job.headLocked) : undefined
  const renderer = new core.Renderer(spec, layout, await wavBytes(job.spatial), headLocked)
  const share = renderer.hasVideo ? 0.5 : 1
  const chunks: Uint8Array<ArrayBuffer>[] = []
  let header: Uint8Array | undefined
  try {
    for (let chunk = renderer.pcm(); chunk; chunk = renderer.pcm()) {
      chunks.push(chunk as Uint8Array<ArrayBuffer>)
      onProgress(renderer.progress() * share)
      await new Promise((resolve) => setTimeout(resolve))
      if (run !== generation) throw new Error('cancelled')
    }
    header = renderer.wavHeader()
  } finally {
    renderer.free()
  }
  if (header) return new Blob([header as Uint8Array<ArrayBuffer>, ...chunks], { type: 'audio/wav' })
  if (run !== generation) throw new Error('cancelled')
  const audio = `/audio-${next++}.s24`
  await ffmpeg.writeFile(audio, new Uint8Array(await new Blob(chunks).arrayBuffer()))
  chunks.length = 0
  const progress = ({ progress }: { progress: number }) => onProgress(0.5 + Math.min(Math.max(progress, 0), 1) / 2)
  ffmpeg.on('progress', progress)
  try {
    const code = await ffmpeg.exec(core.muxArgs(spec, audio))
    if (code !== 0) {
      await ffmpeg.deleteFile(output).catch(() => {})
      throw new Error(`ffmpeg stopped with code ${code}`)
    }
  } finally {
    ffmpeg.off('progress', progress)
    await ffmpeg.deleteFile(audio).catch(() => {})
  }
  if (run !== generation) throw new Error('cancelled')
  const probed = await probe(output)
  const bytes = (await ffmpeg.readFile(output)) as Uint8Array<ArrayBuffer>
  await ffmpeg.deleteFile(output)
  if (probed === null) throw new Error('the written file cannot be read back')
  const rewrite = core.finish(bytes, spec, probed)
  const { keep, freeAt, moov } = rewrite
  rewrite.free()
  if (freeAt !== undefined) bytes.set(new TextEncoder().encode('free'), freeAt)
  return new Blob([bytes.subarray(0, keep), moov as Uint8Array<ArrayBuffer>], { type: 'video/quicktime' })
}
