/// <reference types="vitest" />
import fs from "node:fs";
import path from "node:path";
import { defineConfig, type Plugin } from "vite";
import { viteSingleFile } from "vite-plugin-singlefile";

function inlineSvgPlugin(): Plugin {
  return {
    name: "inline-svg-plugin",
    enforce: "pre",
    transformIndexHtml(html) {
      return html.replace(/<svg-icon\s+([^>]*?)><\/svg-icon>/gi, (_, attrStr) => {
        const src = attrStr.match(/src=["']([^"']+)["']/i)?.[1];
        if (!src) return "";
        const filePath = path.resolve(import.meta.dirname, src);
        const svgContent = fs.readFileSync(filePath, "utf-8").trim();
        const otherAttrs = attrStr.replace(/src=["'][^"']+["']/i, "").trim();
        return svgContent.replace(/<svg\b([^>]*)>/i, `<svg$1 ${otherAttrs}>`);
      });
    },
  };
}

function stripTestIdsPlugin(): Plugin {
  return {
    name: "strip-test-ids-plugin",
    enforce: "post",
    transformIndexHtml(html) {
      if (process.env.STRIP_TEST_IDS !== "1") return html;
      return html.replace(/\s+data-testid=["'][^"']*["']/gi, "");
    },
  };
}

const pkg = JSON.parse(
  fs.readFileSync(path.resolve(import.meta.dirname, "package.json"), "utf-8"),
) as { version: string };

export default defineConfig({
  plugins: [inlineSvgPlugin(), stripTestIdsPlugin(), viteSingleFile()],
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts"],
    exclude: ["e2e/**", "node_modules/**"],
    coverage: {
      provider: "v8",
      include: ["src/**/*.ts"],
      exclude: ["src/**/*.test.ts", "src/main.ts"],
      reporter: ["text", "json", "html"],
      thresholds: {
        lines: 80,
        statements: 80,
        functions: 80,
      },
    },
  },
  build: {
    target: "esnext",
    assetsInlineLimit: 100000000,
    cssCodeSplit: false,
    rollupOptions: {
      output: {
        inlineDynamicImports: true,
      },
    },
  },
});
