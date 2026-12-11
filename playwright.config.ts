import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./tests/ui",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: "http://127.0.0.1:4173",
    viewport: { width: 1280, height: 800 },
    trace: "retain-on-failure",
    // Hosted GPU Qualification only: the headless shell exposes no
    // WebGPU adapter by default (device-loss test skips), while
    // SwiftShader flags provide a software adapter so the forced-loss
    // path actually executes. Unset in all other runs (local/Verify).
    launchOptions: process.env.VEKTA_GPU_SWIFTSHADER
      ? {
          args: [
            "--enable-unsafe-webgpu",
            "--enable-unsafe-swiftshader",
            "--use-angle=swiftshader",
            "--use-webgpu-adapter=swiftshader",
            "--enable-features=Vulkan,VulkanFromANGLE,DefaultANGLEVulkan,WebGPUDeveloperFeatures,AllowSwiftShaderFallback",
            "--disable-vulkan-surface",
          ],
        }
      : undefined,
  },
  projects: [
    {
      name: "chromium",
      use: { ...devices["Desktop Chrome"] },
    },
  ],
  webServer: {
    command: "pnpm exec vite preview --host 127.0.0.1 --port 4173 --strictPort",
    url: "http://127.0.0.1:4173",
    reuseExistingServer: !process.env.CI,
    timeout: 60_000,
  },
});
