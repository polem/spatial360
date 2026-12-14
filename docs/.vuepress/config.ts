import { viteBundler } from '@vuepress/bundler-vite'
import { defaultTheme } from '@vuepress/theme-default'
import { defineUserConfig } from 'vuepress'

const repo = 'https://github.com/polem/spatial360'

export default defineUserConfig({
  lang: 'en-US',
  title: 'Spatial360',
  description: 'Package spatial audio for 360° video, on macOS, Windows and Linux.',
  base: '/spatial360/',
  public: `${import.meta.dirname}/../public`,
  head: [['link', { rel: 'icon', href: '/spatial360/icon.png' }]],
  // The theme imports this helper's client code, which reads VuePress's virtual @temp modules.
  bundler: viteBundler({ viteOptions: { ssr: { noExternal: ['@vuepress/theme-helper'] } } }),
  theme: defaultTheme({
    logo: '/icon.png',
    navbar: [
      { text: 'Guide', link: '/guide.html' },
      { text: 'Web app', link: 'https://polem.github.io/spatial360/app/' },
      { text: 'Download', link: `${repo}/releases/latest` },
    ],
    sidebar: [
      { text: 'Install', link: '/install.html' },
      { text: 'Web app', link: '/web.html' },
      { text: 'Guide', link: '/guide.html' },
      { text: 'Output formats', link: '/formats.html' },
      { text: 'Command line', link: '/cli.html' },
      { text: 'Troubleshooting', link: '/troubleshooting.html' },
    ],
    socialLinks: [{ icon: 'github', link: repo }],
    editLink: { pattern: `${repo}/edit/main/docs/:path`, text: 'Edit this page on GitHub' },
  }),
})
