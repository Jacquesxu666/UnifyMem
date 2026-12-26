# UnifyMem Website (`apps/web`)

Minimalist, Apple-style bilingual (English / Simplified Chinese) landing page for UnifyMem with Light/Dark mode, interactive product screenshots, Open-Core pricing, and a configurable Founding Family pre-sale & Waitlist modal.

## Local development

```bash
cd apps/web
pnpm install
pnpm dev       # http://localhost:5173
pnpm build     # type-check + production bundle -> dist/
pnpm preview   # preview dist/ locally
```

## Optional checkout & waitlist configuration

Copy `.env.example` to `.env.local` (or set the same environment variables in Cloudflare Pages / Vercel):

| Variable | Purpose | Example |
| :--- | :--- | :--- |
| `VITE_FOUNDING_CHECKOUT_URL` | Direct checkout link shown in the Founding Family modal (Polar.sh, Lemon Squeezy, Paddle) | `https://buy.polar.sh/...` |
| `VITE_WAITLIST_ENDPOINT` | JSON `POST` endpoint for email waitlist / team reservations (Formspree, Cloudflare Worker, Resend) | `https://formspree.io/f/...` |
| `VITE_CONTACT_EMAIL` | Optional fallback `mailto:` address when no webhook is set (defaults to GitHub Discussions when blank) | `hello@unifymem.com` |

When neither URL is set, the modal gracefully saves reservations in `localStorage` and gives visitors one-click links to GitHub Discussions and a copyable reservation summary.

## Deploy in 1 minute

### Cloudflare Pages (recommended, free)
1. Connect `Jacquesxu666/UnifyMem` in Cloudflare Pages.
2. Set **Root directory** to `apps/web`.
3. Set **Build command** to `pnpm build` and **Output directory** to `dist`.
4. Add any optional `VITE_*` environment variables and bind your custom domain (`unifymem.com`).

### Vercel
1. Import `Jacquesxu666/UnifyMem` in Vercel.
2. Set **Root Directory** to `apps/web` (Vite preset auto-detected).
3. Add optional `VITE_*` environment variables and deploy.
