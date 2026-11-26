# Ontology-driven Perspective views

## Result on the mini

The approved project is `KyubiScreenProof`. Its four generated resources came from `~/kyubi-seed/.live-15c/model-preview/views`. The SHA-256 of `generated-set.json` is `e65c0e13fba9b8acc0c7d6d48f3b9b0fc704e3feb166154a5f9adf4819d42d7e`. All eight generated files matched their manifest digests before installation.

The project files are under `~/ignition/data/projects/KyubiScreenProof/`. The following list is relative to that folder.

- `project.json` declares the dedicated project.
- `com.inductiveautomation.perspective/views/{tank,pump,motor,valve}/` each contains the generated `view.json` and `resource.json`.
- `com.inductiveautomation.perspective/page-config/` contains `config.json` and `resource.json`. The configured paths are `/` and `/tank` for the tank, plus `/pump`, `/motor` and `/valve`.

A project-scoped import of the same files with overwrite disabled returned HTTP 403. The Perspective client returned HTTP 404 for the new project. The owner can import `~/kyubi-seed/.live-15c/KyubiScreenProof.zip` or run the project scan when the open Designer session permits it. Session screenshot and binding readback are pending. The tank level, pump flow, motor speed and valve state have no verified live values while the proof MQTT broker is offline.

To remove the installation after activation, delete only `KyubiScreenProof` on the Gateway Projects page and verify its client URL is unavailable. If registration is still pending, remove only the above dedicated project folder and have the owner confirm the Projects list. The preview and import ZIP reside separately in the lane's proof folder.

## Runtime selection

A selected dictionary can declare a relative `representation_folder` containing `pack.json`. A child dictionary inherits its parent's folder unless it declares a replacement. Generating machine views reads the selected file within the generator's file byte limit. The pack's policy defines the fallback and boolean roles, boolean encodings, meanings that retain their own widgets, indicator and trend widgets, and allowed site image extensions.
