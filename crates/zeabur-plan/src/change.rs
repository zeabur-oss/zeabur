//! What a person asks to change, and what a plan says about it.
#![cfg_attr(
    feature = "openapi",
    expect(
        clippy::large_unopt_stack_frames,
        reason = "the derived schema of `Change` builds every variant in one function"
    )
)]

use std::collections::{BTreeMap, BTreeSet};

use json_patch::PatchOperation;
use k8s_openapi::jiff::Timestamp;
use serde::{Deserialize, Serialize};
#[expect(
    clippy::disallowed_types,
    reason = "a plan's working object is a Value edited by JSON Patch"
)]
use serde_json::Value;
use zeabur_model::id::ObjectKey;
use zeabur_model::{
    GapRule, ImagePolicy, PodSecurityLevel, ProjectIcon, StartCommand, TaskConcurrency,
    TransportProtocol, UpdateWindow, WorkloadRef,
};

use crate::built_service::{BuiltServiceChange, SetBuildChange};
#[cfg(feature = "openapi")]
use crate::checks::ProbeFields;
use crate::checks::{ProbeRequest, ResourceRef, VolumeRequest};
use crate::compose::ComposeChange;
use crate::image_service::ImageServiceChange;
use crate::rules::{EnvEdit, FieldChange, SecretValueFrom};
use crate::servers::ServersChange;

#[expect(
    clippy::disallowed_types,
    reason = "a planned write is an object of any kind or a JSON Patch, as JSON"
)]
type RawObject = Value;

/// Which new images Keel moves a workload to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Update {
    /// None: the person deploys each image.
    Off,
    /// Each image a Zeabur Builder `Build` pushes.
    #[serde(rename_all = "camelCase")]
    NewBuilds {
        /// The `Build` whose new images Keel is told of.
        build: String,
        /// Keel's native webhook, `…/v1/webhooks/native`.
        webhook: String,
    },
    /// New tags of the image in its registry, which Keel looks for itself.
    #[serde(rename_all = "camelCase")]
    Image {
        /// Which versions.
        policy: ImagePolicy,
        /// When Keel looks; every hour when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<UpdateWindow>,
    },
}

// `zeabur-api` resolves `PageServer` and `Template` into other changes before the planner sees
// them. The planner rejects them.
/// One change a person asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Change {
    /// Set or remove environment variables of one container of a workload.
    #[serde(rename_all = "camelCase")]
    Env {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// The variables to set or remove.
        changes: Vec<EnvEdit>,
    },
    /// Set or remove keys of a ConfigMap or Secret.
    #[serde(rename_all = "camelCase")]
    Data {
        /// `ConfigMap` or `Secret`.
        kind: DataKind,
        /// Its name.
        name: String,
        /// The version read by the editor. Omit only for changes without a prior read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource_version: Option<String>,
        /// The keys to set or remove.
        changes: Vec<DataEdit>,
    },
    /// Keep one file across restarts.
    #[serde(rename_all = "camelCase")]
    KeepFile {
        /// The version of the kept file to replace. Omit to create a new file.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource_version: Option<String>,
        /// The service.
        workload: WorkloadRef,
        /// The container that reads it.
        container: String,
        /// Its absolute path.
        path: String,
        /// The file's bytes.
        content: FileContent,
        /// Keep it in a Secret.
        secret: bool,
    },
    /// Stop mounting a file kept through Files.
    StopKeepingFile {
        /// The service.
        workload: WorkloadRef,
        /// The container that reads it.
        container: String,
        /// Its absolute path.
        path: String,
    },
    /// Route a new hostname to a workload.
    AddDomain(AddDomainChange),
    /// Replace a hostname of a route with another.
    #[serde(rename_all = "camelCase")]
    RenameDomain {
        /// The route.
        route: RouteRef,
        /// The hostname now.
        from: String,
        /// The hostname wanted.
        to: String,
    },
    /// Stop routing a hostname.
    #[serde(rename_all = "camelCase")]
    RemoveDomain {
        /// The route.
        route: RouteRef,
        /// The hostname.
        hostname: String,
    },
    /// Redirect a hostname to another hostname, or stop (see the `access` module).
    Redirect(RedirectChange),
    /// Ask for a user name and password on every hostname of an Ingress, or stop (see the
    /// `access` module).
    BasicAuth(BasicAuthChange),
    /// Let only these client addresses reach every hostname of an Ingress, or stop (see the
    /// `ip_limits` module).
    IpAllow(IpAllowChange),
    /// Let a workload's pods connect only to these addresses, its project and cluster DNS, or
    /// stop (see the `ip_limits` module).
    EgressLimit(EgressLimitChange),
    /// Write the HTML of the project's error pages, in the ConfigMap of its page server (see the
    /// `error_pages` module).
    ErrorPageHtml(ErrorPageHtml),
    /// Deploy the page server from Zeabur Catalog's `error-pages` template, with this HTML in
    /// place of the template's pages. The API opens it as a [`Change::Template`] and writes the
    /// HTML into the template's ConfigMap of pages.
    PageServer(ErrorPageHtml),
    /// Deploy a template of Zeabur Catalog in the project. The API renders it and opens it into
    /// the `create` of each object. The values of its generated inputs are Secrets that the same
    /// request creates.
    Template(TemplateChange),
    /// Write a template of Zeabur Catalog that the project has again, from the catalogue's
    /// revision: a server-side apply of each object as `zeabur-catalog`. Planned alone.
    UpgradeTemplate(TemplateUpgrade),
    /// Show the project's error pages on every hostname of an Ingress, or stop.
    ErrorPages(ErrorPagesChange),
    /// Show the maintenance page on a hostname instead of its workload, or stop.
    Maintenance(MaintenanceChange),
    /// Change where the certificate of one hostname of an Ingress comes from (see the
    /// `certificates` module).
    Certificate(CertificateChange),
    /// Give a container every key of a ConfigMap or Secret as variables (`envFrom`), or stop
    /// (see the `shared` module).
    EnvImport(EnvImportChange),
    /// Open a port of a workload to the internet with a `LoadBalancer` Service, or close it (see
    /// the `public_port` module).
    PublicPort(PublicPortChange),
    /// Replace a workload's pods, as `kubectl rollout restart` does.
    #[serde(rename_all = "camelCase")]
    Restart {
        /// The workload.
        workload: WorkloadRef,
    },
    /// Replace the pods of an operator's owner root, as `kubectl cnpg restart` does: set the
    /// `kubectl.kubernetes.io/restartedAt` annotation on the root, which the operator copies to
    /// each pod and rolls the pods whose copy differs. The API refuses a root whose operator
    /// does not restart on this annotation.
    #[serde(rename_all = "camelCase")]
    RestartRoot {
        /// The root's resource.
        resource: ResourceRef,
        /// Its name.
        name: String,
    },
    /// Return a workload's pod template to an earlier release, as `kubectl rollout undo
    /// --to-revision` does. ConfigMap and Secret contents stay as they are.
    #[serde(rename_all = "camelCase")]
    Rollback {
        /// The workload: a Deployment, StatefulSet or DaemonSet.
        workload: WorkloadRef,
        /// The release to return to.
        revision: i64,
    },
    /// Ask for more space on a PersistentVolumeClaim; claims only grow.
    #[serde(rename_all = "camelCase")]
    ExpandVolume {
        /// The claim.
        claim: String,
        /// The new size, a Kubernetes quantity such as `20Gi`.
        size: String,
    },
    /// Add labels and annotations to a PersistentVolumeClaim, such as the ones a backup tool
    /// selects claims by.
    LabelVolume(LabelVolumeChange),
    /// Create a PersistentVolumeClaim and mount it in a container of a workload.
    #[serde(rename_all = "camelCase")]
    AddVolume {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// The volume.
        volume: VolumeRequest,
    },
    /// Move a mount, or make it read-only or writable.
    #[serde(rename_all = "camelCase")]
    EditMount {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// Where it is mounted now.
        mount_path: String,
        /// Where to mount it instead.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_mount_path: Option<String>,
        /// Mount it read-only (or not).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        read_only: Option<bool>,
    },
    /// Mount another PersistentVolumeClaim where a workload mounts `from`, such as one restored
    /// from a backup. A Deployment stops its old pod before it starts the new one (`Recreate`),
    /// since a `ReadWriteOnce` claim is mounted by one node at a time. `from` stays, with its
    /// data.
    #[serde(rename_all = "camelCase")]
    SwapClaim {
        /// The workload.
        workload: WorkloadRef,
        /// The claim it mounts now.
        from: String,
        /// The claim to mount instead.
        to: String,
    },
    /// Stop mounting a volume in a container, and drop it from the pod template once nothing
    /// mounts it. A PersistentVolumeClaim it names stays, with its data.
    #[serde(rename_all = "camelCase")]
    RemoveVolume {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// Where it is mounted.
        mount_path: String,
    },
    /// Set, change or remove a liveness, readiness or startup probe of a container.
    #[serde(rename_all = "camelCase")]
    Probe {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// Which probe.
        probe: ProbeKind,
        /// The fields to change; absent to remove the probe.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(value_type = Option<ProbeFields>))]
        set: Option<ProbeRequest>,
    },
    /// Set what a container runs in place of its image's own command, or go back to that command.
    #[serde(rename_all = "camelCase")]
    StartCommand {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// The command. Absent, or one that names nothing to run: the image's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        set: Option<StartCommand>,
    },
    /// Move the port a container listens on: its declared port, its probes, its `PORT` and the
    /// Services that send traffic to it (see the `port` module).
    #[serde(rename_all = "camelCase")]
    Port {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// The port it is set to listen on now.
        from: i32,
        /// The port it listens on.
        to: i32,
    },
    /// Set the name shown for a service without changing its workload name, labels or pods.
    #[serde(rename_all = "camelCase")]
    SetServiceDisplayName {
        /// The workload.
        workload: WorkloadRef,
        /// The display name. Omit it or leave it blank to follow the workload's app label again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(max_length = 64))]
        display_name: Option<String>,
    },
    /// Set the name shown for what an operator runs, a database or an object store: the
    /// `zeabur.com/display-name` annotation on the operator's owner root. No operator Zeabur
    /// knows restarts pods for it.
    #[serde(rename_all = "camelCase")]
    SetRootDisplayName {
        /// The root's resource.
        resource: ResourceRef,
        /// Its name.
        name: String,
        /// The display name. Omit it or leave it blank to show the object's name again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(max_length = 64))]
        display_name: Option<String>,
    },
    /// Have Stakater Reloader replace a workload's pods when a ConfigMap or Secret it reads
    /// changes, or stop it: the workload's `reloader.stakater.com/auto` annotation (see the
    /// `reload` module).
    #[serde(rename_all = "camelCase")]
    ConfigReload {
        /// The workload: a Deployment, StatefulSet or DaemonSet.
        workload: WorkloadRef,
        /// On or off.
        enabled: bool,
    },
    /// Run another image in one container of a workload.
    #[serde(rename_all = "camelCase")]
    Image {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// The image reference, such as a Zeabur Builder `Build`'s
        /// `status.lastSuccessfulRun.image`.
        image: String,
    },
    /// Build a Zeabur Builder `Build` again: the newest commit of its ref, or the folder uploaded
    /// last (see the `builds` module).
    #[serde(rename_all = "camelCase")]
    Rebuild {
        /// The `Build`.
        build: String,
        /// Whether the build may use the results of earlier ones.
        #[serde(default)]
        cache_policy: CachePolicy,
    },
    /// Start a build of a Zeabur Builder `Build` with an uploaded-folder source, which waits for
    /// the folder: the plan creates its `BuildRun` (see the `builds` module).
    #[serde(rename_all = "camelCase")]
    Upload {
        /// The `Build`.
        build: String,
    },
    /// Set what a Zeabur Builder `Build` builds: its directory, its Dockerfile and its build
    /// variables (see the `builds` module).
    BuildOptions(BuildOptionsChange),
    /// Have Keel move a workload to new images, or stop it (see the `builds` module).
    #[serde(rename_all = "camelCase")]
    AutoUpdate {
        /// The workload: a Deployment, StatefulSet or DaemonSet.
        workload: WorkloadRef,
        /// Which updates, if any.
        update: Update,
    },
    /// Put a workload in a group, or take it out, by its group label (`zeabur.com/group`). The
    /// label is on the workload, not its pod template, so nothing restarts.
    #[serde(rename_all = "camelCase")]
    Group {
        /// The workload.
        workload: WorkloadRef,
        /// The group; absent takes the workload out of its group. The label holds only what
        /// differs from `app.kubernetes.io/part-of`: the group `part-of` names removes the label,
        /// and no group sets it empty when `part-of` names a group.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    /// Run this many pods of a Deployment or StatefulSet.
    #[serde(rename_all = "camelCase")]
    Scale {
        /// The workload.
        workload: WorkloadRef,
        /// The replicas.
        replicas: i32,
    },
    /// Change a container's CPU, memory and ephemeral storage requests and limits. `null` removes
    /// an amount, and each amount left out stays as it is.
    #[serde(rename_all = "camelCase")]
    Resources {
        /// The workload.
        workload: WorkloadRef,
        /// The container; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// Requests, by resource (`cpu`, `memory`, `ephemeral-storage`).
        #[serde(default)]
        requests: BTreeMap<String, Option<String>>,
        /// Limits, the same way.
        #[serde(default)]
        limits: BTreeMap<String, Option<String>>,
    },
    /// Choose the nodes a service may use. Its pods are replaced.
    Servers(ServersChange),
    /// Set the Pod Security level a workload's pods meet (see the `pod_security` module):
    /// `restricted` writes the settings the restricted standard asks for into its pod template;
    /// `baseline` removes the ones that keep an image running as root from starting. The pods
    /// are replaced.
    #[serde(rename_all = "camelCase")]
    SecurityProfile {
        /// The workload: a Deployment, StatefulSet, DaemonSet or CronJob.
        workload: WorkloadRef,
        /// `restricted` or `baseline`.
        profile: PodSecurityLevel,
    },
    /// Replace one object of the project with an edited copy, written as YAML.
    ///
    /// Fields the server sets (`status`, `resourceVersion`, `managedFields`, …) are kept whatever
    /// the copy says. A ConfigMap's or Secret's edit becomes key changes: a Secret value shown
    /// masked and sent back unchanged is kept.
    #[serde(rename_all = "camelCase")]
    Edit {
        /// The object's resource.
        resource: ResourceRef,
        /// Its name.
        name: String,
        /// The edited object, YAML (JSON is YAML too).
        yaml: String,
        /// The object as it was read when the edit began. What changed since stays, and the plan
        /// is refused (`changed_since`) where that is a field the edit changes too. Without it,
        /// the copy replaces the object as it is now.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
        /// Take only `spec` from the copy, merged into the object's spec as a JSON merge patch
        /// (RFC 7386: a null removes a field), and keep the rest of the object, its metadata too.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        spec_only: bool,
    },
    /// Create one object in the project, of any namespaced kind the cluster serves (see the
    /// `create` module). Its namespace is the project's; an object of that name must not exist
    /// yet. Several are created in dependency order, without a transaction.
    #[serde(rename_all = "camelCase")]
    Create {
        /// The object: `apiVersion`, `kind`, `metadata.name`, and its fields. Left out when
        /// `yaml` gives it.
        #[serde(default, skip_serializing_if = "RawObject::is_null")]
        #[cfg_attr(feature = "openapi", schema(value_type = Option<zeabur_model::object_schema::KubeObject>))]
        object: RawObject,
        /// The object as one YAML document, as a person wrote it; a problem with it names the
        /// line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        yaml: Option<String>,
        /// For a Secret: the `stringData` keys whose values the apply makes as random bytes, by
        /// key. The plan shows a stand-in for each.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        generate: BTreeMap<String, Random>,
        /// For a Secret: the values it copies from another Secret of the project. The apply reads
        /// them as the person, so they never travel through the browser or the plan.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copy_from: Option<SecretValues>,
    },
    /// Create a service whose image Zeabur Builder builds from a Git repository or an uploaded
    /// folder: its `Build`, the credentials and variables it reads, and the objects of the service
    /// that runs the image it builds (see the `built_service` module).
    CreateBuiltService(BuiltServiceChange),
    /// Give a running service its `Build`, or change what the one it has builds (see the
    /// `built_service` module): a service with no `Build` of its name gets one, and its container
    /// runs what the `Build` pushes, updated by Keel; a `Build` that exists takes the new source,
    /// method and paths.
    SetBuild(SetBuildChange),
    /// Choose the Build for one container without restarting the workload.
    ChooseBuild {
        /// The service.
        workload: WorkloadRef,
        /// A regular or init container.
        container: String,
        /// A Build pushing to the container's repository.
        build: String,
    },
    /// Stop building a service (see the `built_service` module): delete the `Build` of its name
    /// and the Secrets of its credentials and variables that only it reads, pin each container that
    /// runs what it built to that image's digest, and stop Keel when no other `Build` makes the
    /// service's images.
    #[serde(rename_all = "camelCase")]
    RemoveBuild {
        /// The service.
        workload: WorkloadRef,
    },
    /// Create a service that runs a container image: its Deployment, and the Secrets, claims,
    /// Service and Ingress the change asks for (see the `image_service` module).
    CreateImageService(ImageServiceChange),
    /// Create the services of a Docker Compose file. The API opens it into a
    /// [`Change::CreateImageService`] for each image, and a [`Change::Template`] or a
    /// [`Change::CreateObjectStorage`] for each service an operator makes in place of its image.
    Compose(ComposeChange),
    /// Create object storage from Zeabur Catalog's `seaweedfs` template, with one IAM user for
    /// services and its buckets. The API opens it into a [`Change::Template`] and the `create` of
    /// each of the other objects.
    CreateObjectStorage(NewObjectStorage),
    /// Create a Secret with the keys of an S3 destination from the cluster's list, or set them
    /// in the Secret when it exists and no tool manages it. It is the only change of that Secret
    /// in a plan. The apply reads the destination's Secret as the person and
    /// writes its keys, so they never travel through the browser or the plan. The Secret is
    /// labelled with the destination and names its keys, so a plan that changes the
    /// destination's keys can update it.
    CopyS3Keys(CopyS3KeysChange),
    /// Delete one object of the project, as `kubectl delete` does: what it owns goes after it
    /// (background propagation). Refused for an object Helm, Argo CD or Flux manages, and for one
    /// a controller owns, except a Pod, which its owner replaces (see the `delete` module).
    #[serde(rename_all = "camelCase")]
    Delete {
        /// The object's resource.
        resource: ResourceRef,
        /// Its name.
        name: String,
        /// The `resourceVersion` the object must still have, such as the one an apply returned
        /// for an object it just created; when left out, the version the plan reads.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource_version: Option<String>,
        /// The `metadata.uid` of the object the person saw, so that one that has its name by now
        /// is not deleted in its place; when left out, whichever object the plan reads.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uid: Option<String>,
        /// For a workload: also delete what only the service uses, its Kubernetes Services,
        /// routes, ConfigMaps, Secrets and claims, as `with` chooses (see the `owned` module).
        /// For a database or object store: also delete what Zeabur made for it and nothing
        /// else names. The plan says what stays and why. Other kinds must leave `owned` off.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        owned: bool,
        /// With `owned`, for a workload: the objects to delete with it, from those the plan
        /// offers. When left out, the offered objects Zeabur made for the service, but a
        /// PersistentVolumeClaim, which holds data. An offered object left out stays, and the
        /// plan names it. For a database or an object store: the claims to delete with it, from
        /// those that only have the name of one of its data claims.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        with: Option<Vec<ObjectName>>,
    },
    /// Add the project label and grant Zeabur Builder its role if needed.
    Adopt,
    /// Remove the project label and the matching Zeabur Builder RoleBinding.
    Unadopt,
    /// Delete the project: its database objects, then its Namespace and everything in it, as
    /// `kubectl delete namespace` does (see the `project_deletion` module). Planned on its own.
    DeleteProject,
    /// Finish deleting a project whose Namespace a finalizer holds: remove the finalizers of the
    /// objects the namespace controller waits on, never the Namespace's own (see the
    /// `project_deletion` module). Planned on its own.
    ForceDeleteProject,
    /// Create the project's Namespace, with the project label and, when given, its display
    /// name. Refused when a namespace of that name exists (adopt it instead), and for a name
    /// Kubernetes keeps for itself (`kube-` prefix). Planned on its own.
    #[serde(rename_all = "camelCase")]
    CreateProject {
        /// The name to show instead of the namespace's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(max_length = 64))]
        display_name: Option<String>,
    },
    /// Set the project's details, the Namespace's `zeabur.com/display-name`,
    /// `…/description` and `…/icon` annotations: each one left out (or blank) is removed.
    #[serde(rename_all = "camelCase")]
    Details {
        /// The name to show instead of the namespace's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(max_length = 64))]
        display_name: Option<String>,
        /// What the project is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "openapi", schema(max_length = 500))]
        description: Option<String>,
        /// Its icon.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<ProjectIcon>,
    },
    /// Set the project's build limits, the Namespace's `builder.zeabur.com/build-memory` and
    /// `…/build-cpu` annotations: each one left out (or blank) is removed, so the cluster's
    /// default applies. A value is a Kubernetes quantity above zero.
    #[serde(rename_all = "camelCase")]
    BuildLimits {
        /// The memory limit of one build, such as `2Gi`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        build_memory: Option<String>,
        /// The CPU limit of one build, such as `2` or `500m`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        build_cpu: Option<String>,
    },
    /// Have kube-apiserver warn when a workload of the project breaks the Pod Security
    /// `restricted` level: add the Namespace's `pod-security.kubernetes.io/warn: restricted`
    /// label. A plan's dry run then returns that warning. Refused when the Namespace has a warn
    /// label.
    WarnRestricted,
    /// Skip a suggestion for some services of the project, or list it again: the Namespace's
    /// `zeabur.com/skipped-suggestions` annotation. Refused for a rule that finds what is broken.
    SkipSuggestion {
        /// The rule.
        rule: GapRule,
        /// The services or objects, as `Kind/name` (`about` in the project's gaps).
        about: Vec<String>,
        /// `false` lists it again.
        skipped: bool,
    },
    /// Make a scheduled task from a service: a CronJob that runs a command in a copy of one of
    /// its containers (see the `tasks` module).
    #[serde(rename_all = "camelCase")]
    ScheduleTask {
        /// The service: a Deployment, StatefulSet or DaemonSet.
        from: WorkloadRef,
        /// The container to copy; may be left out when the workload has only one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// The CronJob's name.
        #[cfg_attr(
            feature = "openapi",
            schema(max_length = 52, pattern = "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$")
        )]
        name: String,
        /// When it runs, a cron expression such as `0 3 * * *`.
        schedule: String,
        /// The IANA time zone of the schedule; by default the controller's, usually UTC.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
        /// What each run starts.
        command: StartCommand,
        /// What happens when a run is due while the last one still runs.
        #[serde(default)]
        concurrency: TaskConcurrency,
        /// How many succeeded runs to keep.
        #[cfg_attr(feature = "openapi", schema(minimum = 0, maximum = 100))]
        #[serde(default = "three")]
        keep_succeeded: i32,
        /// How many failed runs to keep.
        #[cfg_attr(feature = "openapi", schema(minimum = 0, maximum = 100))]
        #[serde(default = "one")]
        keep_failed: i32,
    },
    /// Run a CronJob now, as `kubectl create job --from=cronjob/<name>` does, under its
    /// `concurrencyPolicy`: `Forbid` refuses while a run is active, `Replace` deletes the active
    /// runs first.
    #[serde(rename_all = "camelCase")]
    RunTask {
        /// The CronJob.
        cron_job: String,
    },
    /// Change a scheduled task. Each field given replaces the CronJob's; the runs already started
    /// keep going.
    #[serde(rename_all = "camelCase")]
    EditTask {
        /// The CronJob.
        cron_job: String,
        /// When it runs, a cron expression.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        schedule: Option<String>,
        /// The IANA time zone of the schedule; empty removes it, for the controller's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        time_zone: Option<String>,
        /// What each run starts; one that names nothing to run is the image's own command. Only
        /// for a task with one container.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<StartCommand>,
        /// What happens when a run is due while the last one still runs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        concurrency: Option<TaskConcurrency>,
        /// How many succeeded runs to keep.
        #[cfg_attr(feature = "openapi", schema(minimum = 0, maximum = 100))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep_succeeded: Option<i32>,
        /// How many failed runs to keep.
        #[cfg_attr(feature = "openapi", schema(minimum = 0, maximum = 100))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep_failed: Option<i32>,
        /// Stop starting runs on schedule (`spec.suspend`), or start again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        paused: Option<bool>,
    },
    /// Add a debug container to a pod, for a terminal in a container whose image has no shell:
    /// an ephemeral container with a shell image, sharing the target container's processes
    /// (see the `terminal` module). Kubernetes keeps it until the pod is replaced. When one of
    /// Zeabur's still runs for that container, the plan writes nothing and says so. Planned on
    /// its own.
    #[serde(rename_all = "camelCase")]
    DebugContainer {
        /// The pod.
        pod: String,
        /// The container whose processes it shares; by default the pod's default container.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
    },
    /// Start a pod with `kubectl` and `helm` that act as the person, for a terminal (see the
    /// `terminal` module). When the person's tools pod still runs, the plan writes nothing and
    /// says so. Planned on its own.
    ClusterTools,
}

/// How the server plans a request: what it reads and writes, and whether the change goes alone.
/// A request has one class; [`crate::class_of`] refuses a mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanClass {
    /// Changes to the objects in the project.
    Objects,
    /// Project details, adoption and removal, including the Builder RoleBinding.
    Namespace,
    /// A new project's Namespace. Planned alone.
    CreateProject,
    /// Deleting the project. Planned alone.
    DeleteProject,
    /// Finishing a project's deletion. Planned alone.
    ForceDeleteProject,
    /// A debug container for a terminal. Planned alone.
    DebugContainer,
    /// A tools pod for a terminal, written with Zeabur's service account. Planned alone.
    ClusterTools,
    /// A template's upgrade. Planned alone.
    UpgradeTemplate,
}

impl PlanClass {
    /// Whether a change of this class is planned without other changes.
    #[must_use]
    pub const fn alone(self) -> bool {
        match self {
            Self::Objects | Self::Namespace => false,
            Self::CreateProject
            | Self::DeleteProject
            | Self::ForceDeleteProject
            | Self::DebugContainer
            | Self::ClusterTools
            | Self::UpgradeTemplate => true,
        }
    }
}

/// The cluster reads a request needs besides the project's objects. Each is skipped when no
/// change needs it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each read is a separate yes or no"
)]
pub struct ChangeReads {
    /// The cluster's `StorageClasses`.
    pub storage_classes: bool,
    /// The gateways a route can attach to.
    pub gateways: bool,
    /// Whether a config reloader runs.
    pub config_reload: bool,
    /// The project's `Build`s.
    pub builds: bool,
    /// The largest node's allocatable memory and CPU.
    pub node_capacity: bool,
    /// The labels and taints of the nodes.
    pub servers: bool,
    /// What Zeabur made for a deleted database (see the `made` module).
    pub made: bool,
    /// The owners of other kinds that the project's objects name, through which they go with an
    /// object that is deleted.
    pub owners: bool,
}

impl ChangeReads {
    /// The reads of all `changes`.
    #[must_use]
    pub fn of(changes: &[Change]) -> Self {
        changes
            .iter()
            .map(Change::reads)
            .fold(Self::default(), Self::or)
    }

    const fn or(self, other: Self) -> Self {
        Self {
            storage_classes: self.storage_classes || other.storage_classes,
            gateways: self.gateways || other.gateways,
            config_reload: self.config_reload || other.config_reload,
            builds: self.builds || other.builds,
            node_capacity: self.node_capacity || other.node_capacity,
            servers: self.servers || other.servers,
            made: self.made || other.made,
            owners: self.owners || other.owners,
        }
    }
}

impl Change {
    /// A `create` of `object`.
    #[must_use]
    pub const fn create(object: RawObject) -> Self {
        Self::Create {
            object,
            yaml: None,
            generate: BTreeMap::new(),
            copy_from: None,
        }
    }

    /// A `delete` of `name`, a `resource`, whatever its version, and of nothing else.
    #[must_use]
    pub const fn delete(resource: ResourceRef, name: String) -> Self {
        Self::Delete {
            resource,
            name,
            resource_version: None,
            uid: None,
            owned: false,
            with: None,
        }
    }

    /// The workload the change edits, when it names one.
    pub(crate) const fn workload(&self) -> Option<&WorkloadRef> {
        if let Self::Env { workload, .. }
        | Self::KeepFile { workload, .. }
        | Self::StopKeepingFile { workload, .. }
        | Self::Restart { workload }
        | Self::Rollback { workload, .. }
        | Self::AddVolume { workload, .. }
        | Self::EditMount { workload, .. }
        | Self::SwapClaim { workload, .. }
        | Self::RemoveVolume { workload, .. }
        | Self::Probe { workload, .. }
        | Self::StartCommand { workload, .. }
        | Self::Port { workload, .. }
        | Self::SetServiceDisplayName { workload, .. }
        | Self::ConfigReload { workload, .. }
        | Self::Image { workload, .. }
        | Self::AutoUpdate { workload, .. }
        | Self::Group { workload, .. }
        | Self::Scale { workload, .. }
        | Self::Resources { workload, .. }
        | Self::SecurityProfile { workload, .. }
        | Self::ChooseBuild { workload, .. }
        | Self::RemoveBuild { workload } = self
        {
            Some(workload)
        } else if let Self::EnvImport(change) = self {
            Some(&change.workload)
        } else if let Self::PublicPort(change) = self {
            Some(&change.workload)
        } else if let Self::SetBuild(change) = self {
            Some(&change.workload)
        } else {
            None
        }
    }

    /// How the change is planned.
    #[must_use]
    pub const fn class(&self) -> PlanClass {
        match self {
            Self::Env { .. }
            | Self::KeepFile { .. }
            | Self::StopKeepingFile { .. }
            | Self::Data { .. }
            | Self::AddDomain(_)
            | Self::RenameDomain { .. }
            | Self::RemoveDomain { .. }
            | Self::Redirect(_)
            | Self::BasicAuth(_)
            | Self::IpAllow(_)
            | Self::EgressLimit(_)
            | Self::ErrorPageHtml(_)
            | Self::PageServer(_)
            | Self::Template(_)
            | Self::ErrorPages(_)
            | Self::Maintenance(_)
            | Self::Certificate(_)
            | Self::EnvImport(_)
            | Self::PublicPort(_)
            | Self::Restart { .. }
            | Self::RestartRoot { .. }
            | Self::Rollback { .. }
            | Self::ExpandVolume { .. }
            | Self::LabelVolume(_)
            | Self::AddVolume { .. }
            | Self::EditMount { .. }
            | Self::SwapClaim { .. }
            | Self::RemoveVolume { .. }
            | Self::Probe { .. }
            | Self::StartCommand { .. }
            | Self::Port { .. }
            | Self::SetServiceDisplayName { .. }
            | Self::SetRootDisplayName { .. }
            | Self::ConfigReload { .. }
            | Self::Image { .. }
            | Self::Rebuild { .. }
            | Self::Upload { .. }
            | Self::BuildOptions(_)
            | Self::AutoUpdate { .. }
            | Self::Group { .. }
            | Self::Scale { .. }
            | Self::Resources { .. }
            | Self::SecurityProfile { .. }
            | Self::Servers(_)
            | Self::Edit { .. }
            | Self::Create { .. }
            | Self::CreateBuiltService(_)
            | Self::ChooseBuild { .. }
            | Self::SetBuild(_)
            | Self::RemoveBuild { .. }
            | Self::CreateImageService(_)
            | Self::Compose(_)
            | Self::CreateObjectStorage(_)
            | Self::CopyS3Keys(_)
            | Self::Delete { .. }
            | Self::ScheduleTask { .. }
            | Self::RunTask { .. }
            | Self::EditTask { .. } => PlanClass::Objects,
            Self::Adopt
            | Self::Unadopt
            | Self::Details { .. }
            | Self::BuildLimits { .. }
            | Self::WarnRestricted
            | Self::SkipSuggestion { .. } => PlanClass::Namespace,
            Self::CreateProject { .. } => PlanClass::CreateProject,
            Self::DeleteProject => PlanClass::DeleteProject,
            Self::ForceDeleteProject => PlanClass::ForceDeleteProject,
            Self::DebugContainer { .. } => PlanClass::DebugContainer,
            Self::ClusterTools => PlanClass::ClusterTools,
            Self::UpgradeTemplate(_) => PlanClass::UpgradeTemplate,
        }
    }

    /// The cluster reads the change needs besides the project's objects.
    #[must_use]
    #[expect(clippy::too_many_lines, reason = "one arm per change kind")]
    pub fn reads(&self) -> ChangeReads {
        let none = ChangeReads::default();
        match self {
            Self::ExpandVolume { .. } | Self::AddVolume { .. } => ChangeReads {
                storage_classes: true,
                ..none
            },
            Self::AddDomain(_) => ChangeReads {
                gateways: true,
                ..none
            },
            Self::RenameDomain { route, .. } => ChangeReads {
                gateways: route.kind == RouteKind::HttpRoute,
                ..none
            },
            Self::KeepFile { .. } | Self::Data { .. } => ChangeReads {
                config_reload: true,
                ..none
            },
            Self::Edit { resource, .. } => ChangeReads {
                config_reload: resource.group.is_empty()
                    && matches!(resource.resource.as_str(), "configmaps" | "secrets"),
                ..none
            },
            Self::CreateBuiltService(_)
            | Self::BuildOptions(_)
            | Self::ChooseBuild { .. }
            | Self::SetBuild(_)
            | Self::RemoveBuild { .. } => ChangeReads {
                builds: true,
                ..none
            },
            Self::BuildLimits { .. } => ChangeReads {
                node_capacity: true,
                ..none
            },
            Self::Servers(_) => ChangeReads {
                servers: true,
                ..none
            },
            Self::Delete {
                resource,
                name,
                owned,
                ..
            } => ChangeReads {
                made: *owned && crate::owned::workload_of(resource, name).is_none(),
                builds: *owned && crate::owned::workload_of(resource, name).is_some(),
                owners: true,
                ..none
            },
            Self::RemoveDomain { .. } => ChangeReads {
                owners: true,
                ..none
            },
            Self::Env { .. }
            | Self::StopKeepingFile { .. }
            | Self::Redirect(_)
            | Self::BasicAuth(_)
            | Self::IpAllow(_)
            | Self::EgressLimit(_)
            | Self::ErrorPageHtml(_)
            | Self::PageServer(_)
            | Self::Template(_)
            | Self::UpgradeTemplate(_)
            | Self::ErrorPages(_)
            | Self::Maintenance(_)
            | Self::Certificate(_)
            | Self::EnvImport(_)
            | Self::PublicPort(_)
            | Self::Restart { .. }
            | Self::RestartRoot { .. }
            | Self::Rollback { .. }
            | Self::LabelVolume(_)
            | Self::EditMount { .. }
            | Self::SwapClaim { .. }
            | Self::RemoveVolume { .. }
            | Self::Probe { .. }
            | Self::StartCommand { .. }
            | Self::Port { .. }
            | Self::SetServiceDisplayName { .. }
            | Self::SetRootDisplayName { .. }
            | Self::ConfigReload { .. }
            | Self::Image { .. }
            | Self::Rebuild { .. }
            | Self::Upload { .. }
            | Self::AutoUpdate { .. }
            | Self::Group { .. }
            | Self::Scale { .. }
            | Self::Resources { .. }
            | Self::SecurityProfile { .. }
            | Self::Create { .. }
            | Self::CreateImageService(_)
            | Self::Compose(_)
            | Self::CreateObjectStorage(_)
            | Self::CopyS3Keys(_)
            | Self::Adopt
            | Self::Unadopt
            | Self::DeleteProject
            | Self::ForceDeleteProject
            | Self::CreateProject { .. }
            | Self::Details { .. }
            | Self::WarnRestricted
            | Self::SkipSuggestion { .. }
            | Self::ScheduleTask { .. }
            | Self::RunTask { .. }
            | Self::EditTask { .. }
            | Self::DebugContainer { .. }
            | Self::ClusterTools => none,
        }
    }
}

/// Values of a Secret that another one copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct SecretValues {
    /// The Secret they are read from, in the project.
    pub secret: String,
    /// The keys; the copy has the same ones.
    pub keys: Vec<String>,
}

/// The Secret of a [`Change::CopyS3Keys`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct CopyS3KeysChange {
    /// The destination's name.
    pub destination: String,
    /// The Secret: `metadata.name`, `metadata.labels`, `type` and `stringData` with its other
    /// keys, nothing else.
    #[cfg_attr(feature = "openapi", schema(value_type = zeabur_model::object_schema::KubeObject))]
    pub object: RawObject,
    /// The key the access key ID goes under.
    pub access_key_id: String,
    /// The key the secret access key goes under.
    pub secret_access_key: String,
    /// The `stringData` keys whose values the apply makes as random bytes, by key. The plan
    /// shows a stand-in for each.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub generate: BTreeMap<String, Random>,
}

const fn yes() -> bool {
    true
}

const fn three() -> i32 {
    3
}

const fn one() -> i32 {
    1
}

/// A [`Change::LabelVolume`]. A key the claim has already is set to the new value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct LabelVolumeChange {
    /// The claim.
    pub claim: String,
    /// Labels to set.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// Annotations to set.
    #[serde(default)]
    pub annotations: BTreeMap<String, String>,
}

/// A [`Change::Redirect`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct RedirectChange {
    /// The route.
    pub route: RouteRef,
    /// The hostname that redirects.
    pub hostname: String,
    /// The hostname to redirect to; absent stops the redirect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// `301 Moved Permanently` when true, else `302 Found`.
    #[serde(default = "yes")]
    pub permanent: bool,
}

/// A [`Change::EnvImport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct EnvImportChange {
    /// The workload.
    pub workload: WorkloadRef,
    /// The container; may be left out when the workload has only one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    /// `ConfigMap` or `Secret`.
    pub kind: DataKind,
    /// Its name.
    pub name: String,
    /// Stop importing it instead.
    #[serde(default)]
    pub remove: bool,
}

/// A [`Change::BuildOptions`]. A field left out stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct BuildOptionsChange {
    /// The `Build`.
    pub build: String,
    /// The build context inside the repository or folder, `spec.source.contextDir`. Empty: its
    /// root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "openapi",
        schema(
            max_length = 1024,
            pattern = "^([A-Za-z0-9_@+-][A-Za-z0-9._@+-]*(/[A-Za-z0-9_@+-][A-Za-z0-9._@+-]*)*)?$"
        )
    )]
    pub context_dir: Option<String>,
    /// The Dockerfile, relative to the context, `spec.source.dockerfile`. Empty: `Dockerfile`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "openapi",
        schema(
            max_length = 1024,
            pattern = "^([A-Za-z0-9_@+-][A-Za-z0-9._@+-]*(/[A-Za-z0-9_@+-][A-Za-z0-9._@+-]*)*)?$"
        )
    )]
    pub dockerfile: Option<String>,
    /// The build variables to set or remove, `spec.env`. A `value` goes in the `Build`'s Secret,
    /// `<build>-build-env`, never in the `Build`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<EnvEdit<SecretValueFrom>>,
    /// How it builds, `spec.builderRef`. The source and its credentials stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<BuildMethod>,
}

/// Whether a build may use the results of earlier ones, a `BuildRun`'s `spec.cachePolicy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum CachePolicy {
    /// Use the build cache and the saved plan.
    #[default]
    Use,
    /// Plan and run every step again.
    Ignore,
}

/// How Zeabur Builder builds a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum BuildMethod {
    /// Railpack picks the language.
    Railpack,
    /// The folder's Dockerfile.
    Dockerfile,
    /// A model writes a Dockerfile, and later runs build the one it saved (the `agent`
    /// `ClusterBuilder`).
    Agent,
}

impl BuildMethod {
    /// The `ClusterBuilder` a `Build` names in `spec.builderRef`.
    #[must_use]
    pub const fn builder_ref(self) -> &'static str {
        match self {
            Self::Railpack => "railpack",
            Self::Dockerfile => "dockerfile",
            Self::Agent => "agent",
        }
    }
}

/// A variable and its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct NameValue {
    /// The variable's name.
    pub name: String,
    /// Its value.
    pub value: String,
}

/// A [`Change::PublicPort`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PublicPortChange {
    /// The workload.
    pub workload: WorkloadRef,
    /// The workload's Service that has the port.
    pub service: String,
    /// The Service port.
    pub port: i32,
    /// The protocol of that port: a Service can have the same number on more than one.
    pub protocol: TransportProtocol,
    /// The port on the internet: the `port` of the `LoadBalancer` Service. Without it, the
    /// Service port. A close ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(minimum = 1, maximum = 65535))]
    pub external: Option<i32>,
    /// Close the port instead: delete the `LoadBalancer` Service that opened it.
    #[serde(default)]
    pub remove: bool,
}

/// A [`Change::BasicAuth`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct BasicAuthChange {
    /// The Ingress.
    pub route: RouteRef,
    /// The one user that may sign in; absent stops asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<BasicAuthUser>,
}

/// The user of a [`Change::BasicAuth`]. Zeabur keeps only a bcrypt hash of the password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct BasicAuthUser {
    /// The user name; no colon.
    pub username: String,
    /// The password, 8 to 72 bytes.
    pub password: String,
}

impl std::fmt::Debug for BasicAuthUser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BasicAuthUser")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// A [`Change::ErrorPageHtml`] or [`Change::PageServer`]: the HTML of each page. A page left out
/// keeps its HTML.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ErrorPageHtml {
    /// `502.html`: the workload sent no valid answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bad_gateway: Option<String>,
    /// `503.html`: the workload cannot answer now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_unavailable: Option<String>,
    /// `504.html`: the workload did not answer in time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_timeout: Option<String>,
    /// `maintenance.html`: what a hostname in maintenance shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintenance: Option<String>,
}

/// A [`Change::Template`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct TemplateChange {
    /// Save the rendered base and patches as a versioned installation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub record_release: bool,
    /// Edited YAML or JSON Patch by apiVersion/kind/name from the rendered preview.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub edits: BTreeMap<String, String>,
    /// The template's id (`miniflux`).
    pub template: String,
    /// The template's `revision` in the list the form was built from.
    pub revision: String,
    /// The domain, for a template that routes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// The values of the inputs that are not generated, by name.
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    /// The name shown for the install's main service, as `setServiceDisplayName` sets it later.
    /// It is the person's own setting: the saved release does not hold it, and an upgrade keeps
    /// it. A template without a main service takes none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(max_length = 64))]
    pub display_name: Option<String>,
}

/// A [`Change::CreateObjectStorage`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct NewObjectStorage {
    /// The store's name.
    pub name: String,
    /// The disk its files are on, a Kubernetes quantity such as `10Gi`.
    pub storage: String,
    /// The `StorageClass` of its disks; the cluster's default when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    /// The S3 names of its buckets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buckets: Vec<String>,
}

/// A [`Change::UpgradeTemplate`].
///
/// A field that another manager owns with another value is one the person changed, in Zeabur or
/// with `kubectl`. The plan lists it as a conflict of its object and keeps it: the apply leaves the
/// field out. A field `take` lists gets the template's value: the apply is forced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct TemplateUpgrade {
    /// The active installation revision whose saved settings the person asks to read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_revision: Option<u32>,
    /// Reapply this successful revision as a new version instead of upgrading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_revision: Option<u32>,
    /// The template's id (`miniflux`).
    pub template: String,
    /// The template's `revision` in the list the form was built from.
    pub revision: String,
    /// The domain, for a template that routes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// The values of the inputs that are not generated, by name.
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    /// The fields that take the template's value, by object.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub take: Vec<TakeOver>,
}

/// The fields of one object that Zeabur takes over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct TakeOver {
    /// The object's kind.
    pub kind: String,
    /// Its name.
    pub name: String,
    /// Its namespace, for a namespaced object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// The fields, as a conflict names them.
    pub fields: Vec<String>,
}

/// A field of an object that another field manager owns with another value than Zeabur writes.
///
/// A server-side apply that is not forced fails with a conflict that names the field and its
/// manager [ssa-conflicts]. A forced apply takes the field over.
///
/// [ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct FieldConflict {
    /// The field, as kube-apiserver names it, such as `.spec.version`.
    pub field: String,
    /// The field manager that owns it, such as `kubectl`.
    pub manager: String,
    /// The value now, YAML; absent when Zeabur cannot find the field in the object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
    /// The value Zeabur writes, YAML; absent when Zeabur cannot find the field in the object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zeabur: Option<String>,
    /// The manager is a controller that writes the field again from its own source, such as
    /// Flux or Argo CD, so a value Zeabur writes does not stay.
    pub controller: bool,
}

/// A [`Change::IpAllow`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct IpAllowChange {
    /// The Ingress.
    pub route: RouteRef,
    /// Limit when true; stop when false.
    pub enabled: bool,
    /// The addresses that may connect: IP addresses or CIDR ranges. At least one when `enabled`.
    #[serde(default)]
    pub cidrs: Vec<String>,
}

/// A [`Change::EgressLimit`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct EgressLimitChange {
    /// The workload.
    pub workload: WorkloadRef,
    /// Limit when true; stop when false.
    pub enabled: bool,
    /// The addresses its pods may connect to besides the project and DNS: IP addresses or CIDR
    /// ranges. May be empty when `enabled`: then nothing outside the project is reachable.
    #[serde(default)]
    pub cidrs: Vec<String>,
}

/// A [`Change::ErrorPages`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ErrorPagesChange {
    /// The Ingress.
    pub route: RouteRef,
    /// Show the pages when true; stop when false.
    pub enabled: bool,
}

/// A [`Change::Maintenance`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceChange {
    /// The route.
    pub route: RouteRef,
    /// The hostname.
    pub hostname: String,
    /// Show the maintenance page when true; send requests to the workload again when false.
    pub enabled: bool,
}

/// The probes of a container [k8s-probes].
///
/// [k8s-probes]: https://kubernetes.io/docs/concepts/configuration/liveness-readiness-startup-probes/
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum ProbeKind {
    /// Restarts the container when it fails.
    Liveness,
    /// Takes the pod out of its Services while it fails.
    Readiness,
    /// Holds the other two until it succeeds once.
    Startup,
}

impl ProbeKind {
    /// The container field (`livenessProbe`, …).
    #[must_use]
    pub const fn field(self) -> &'static str {
        match self {
            Self::Liveness => "livenessProbe",
            Self::Readiness => "readinessProbe",
            Self::Startup => "startupProbe",
        }
    }
}

/// Text or base64-encoded file contents.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum FileContent {
    /// UTF-8 text.
    Text(String),
    /// Binary content in standard base64.
    Base64(String),
}

impl std::fmt::Debug for FileContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<file contents>")
    }
}

/// A ConfigMap or a Secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum DataKind {
    /// `v1` `ConfigMap`.
    ConfigMap,
    /// `v1` `Secret`.
    Secret,
}

/// One requested change to a ConfigMap or Secret key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum DataEdit {
    /// Set a key, new or not.
    Set {
        /// The key.
        key: String,
        /// The value; for a Secret, the plain text (Zeabur encodes it).
        value: String,
    },
    /// Set a key the object does not have yet.
    Add {
        /// The key.
        key: String,
        /// The value, as for `set`.
        value: String,
    },
    /// Remove a key.
    Remove {
        /// The key.
        key: String,
    },
}

impl DataEdit {
    /// The key.
    #[must_use]
    pub const fn key(&self) -> &String {
        match self {
            Self::Set { key, .. } | Self::Add { key, .. } | Self::Remove { key } => key,
        }
    }

    /// The value the key gets; `None` for a removal.
    #[must_use]
    pub const fn value(&self) -> Option<&String> {
        match self {
            Self::Set { value, .. } | Self::Add { value, .. } => Some(value),
            Self::Remove { .. } => None,
        }
    }
}

/// A [`Change::AddDomain`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddDomainChange {
    /// The workload.
    pub workload: WorkloadRef,
    /// The hostname.
    pub hostname: String,
    /// What routes it. Left out: a route that already leads to the workload and can take the
    /// hostname, else a new Ingress.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<DomainRoute>,
}

impl AddDomainChange {
    /// The certificate the person chose.
    #[must_use]
    pub const fn certificate(&self) -> Option<&CertificateSource> {
        match &self.route {
            Some(DomainRoute::Ingress { certificate }) => certificate.as_ref(),
            Some(DomainRoute::Gateway(_)) | None => None,
        }
    }
}

/// The kind of route a new hostname goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum DomainRoute {
    /// An Ingress.
    Ingress {
        /// Where its certificate comes from; left out: as the Ingress already does, else the
        /// chart's `ClusterIssuer` (see the `certificates` module).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        certificate: Option<CertificateSource>,
    },
    /// An `HTTPRoute` on this Gateway, whose listener has the certificate.
    Gateway(GatewayParent),
}

/// A Gateway, or one of its listeners, that a new `HTTPRoute` attaches to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GatewayParent {
    /// The Gateway's namespace.
    pub namespace: String,
    /// The Gateway's name.
    pub name: String,
    /// The listener; absent: every listener that accepts the route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_name: Option<String>,
}

/// A [`Change::Certificate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct CertificateChange {
    /// The route; only an Ingress names its certificates.
    pub route: RouteRef,
    /// The hostname.
    pub hostname: String,
    /// Where its certificate comes from.
    pub certificate: CertificateSource,
}

/// Where the certificate of a hostname comes from.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CertificateSource {
    /// cert-manager issues and renews it through this `ClusterIssuer`.
    Issuer {
        /// The `ClusterIssuer`.
        name: String,
    },
    /// The person's own certificate, kept in a `kubernetes.io/tls` Secret. Nothing renews it.
    Own {
        /// The certificate, then its intermediates, PEM.
        certificate: String,
        /// Its private key, PEM. It is never shown again.
        key: String,
    },
}

impl std::fmt::Debug for CertificateSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Issuer { name } => f.debug_struct("Issuer").field("name", name).finish(),
            Self::Own { .. } => f.debug_struct("Own").finish_non_exhaustive(),
        }
    }
}

/// A route object: an Ingress or a Gateway API `HTTPRoute`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteRef {
    /// `Ingress` or `HTTPRoute`.
    pub kind: RouteKind,
    /// Its name.
    pub name: String,
}

/// The kinds of route object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum RouteKind {
    /// `networking.k8s.io/v1` `Ingress`.
    Ingress,
    /// `gateway.networking.k8s.io/v1` `HTTPRoute`.
    #[serde(rename = "HTTPRoute")]
    HttpRoute,
}

/// What a person asks to change, as one plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    /// The changes, applied in order.
    pub changes: Vec<Change>,
}

/// The object a planned write addresses.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "openapi", schema(as = PlanTarget))]
pub struct Target {
    /// `apiVersion`.
    pub api_version: String,
    /// The kind.
    pub kind: String,
    /// The resource (plural).
    pub plural: String,
    /// The name.
    pub name: String,
}

impl Target {
    pub(crate) fn object_key<'a>(&'a self, project: &'a str) -> ObjectKey<'a> {
        let namespace = if self.namespaced() { project } else { "" };
        ObjectKey::new(&self.api_version, &self.plural, namespace, &self.name)
    }

    /// The object `name` of the k8s-openapi type `K`.
    #[must_use]
    pub fn of<K: k8s_openapi::Resource>(name: &str) -> Self {
        Self {
            api_version: K::API_VERSION.to_owned(),
            kind: K::KIND.to_owned(),
            plural: K::URL_PATH_SEGMENT.to_owned(),
            name: name.to_owned(),
        }
    }

    /// The project's Namespace.
    #[must_use]
    pub fn namespace(name: &str) -> Self {
        Self::of::<k8s_openapi::api::core::v1::Namespace>(name)
    }

    /// Whether the object lives in the project's namespace: every object a plan writes does,
    /// except the Namespace itself.
    #[must_use]
    pub fn namespaced(&self) -> bool {
        !(self.api_version == "v1" && self.plural == "namespaces")
    }
}

/// The field manager a create or an apply names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum FieldManager {
    /// `zeabur`: every write Zeabur makes, a person's edits included.
    #[default]
    #[serde(rename = "zeabur")]
    Zeabur,
    /// `zeabur-catalog`: the server-side applies of a Zeabur Catalog template's objects, when
    /// they are created and when the template is upgraded.
    #[serde(rename = "zeabur-catalog")]
    Catalog,
    /// `zeabur-settings`: the settings of a cluster component, as the components page writes them.
    /// They are the person's, so an apply takes every field.
    #[serde(rename = "zeabur-settings")]
    Settings,
}

impl FieldManager {
    /// The name `managedFields` records.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Zeabur => zeabur_model::kernel::names::FIELD_MANAGER,
            Self::Catalog => zeabur_model::kernel::names::CATALOG_FIELD_MANAGER,
            Self::Settings => zeabur_model::kernel::names::SETTINGS_FIELD_MANAGER,
        }
    }

    /// Whether it is [`FieldManager::Zeabur`], which a write leaves out.
    #[must_use]
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes a reference"
    )]
    pub const fn is_zeabur(&self) -> bool {
        matches!(self, Self::Zeabur)
    }
}

/// How a planned write changes its object: a new object is created whole, an existing one is
/// patched or deleted.
///
/// Creations and patches go as the field manager `zeabur`, unless a create or an apply names
/// another. The review tries this write and the apply sends it, unchanged but for its [`Fill`]s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
#[cfg_attr(feature = "openapi", schema(as = PlannedWrite))]
pub enum Write {
    /// A new object; it fails if one of that name exists by then.
    #[serde(rename_all = "camelCase")]
    Create {
        /// The object, `apiVersion`, `kind` and `metadata` included.
        #[cfg_attr(feature = "openapi", schema(value_type = zeabur_model::object_schema::KubeObject))]
        body: RawObject,
        /// The manager that applies the object again later, and so owns its fields from the
        /// start; `zeabur` creates every other one with a `POST`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field_manager: Option<FieldManager>,
    },
    /// An RFC 6902 JSON Patch of the object with this `uid`, made with [`Write::patch`]. Its
    /// first operation tests `metadata.generation` (or, for an object without one,
    /// `metadata.resourceVersion`), and its `test` operations check every value it replaces or
    /// removes.
    #[serde(rename_all = "camelCase")]
    Patch {
        /// The `metadata.uid` of the object as read; the apply tests it first.
        uid: String,
        /// The operations.
        operations: Vec<PatchOperation>,
    },
    /// An RFC 7386 JSON Merge Patch that copies keys into a Secret without reading its values.
    /// The body of one for an object that was read names its `metadata.resourceVersion`, so an
    /// object changed since the plan is refused with `409 Conflict`.
    #[serde(rename_all = "camelCase")]
    MergePatch {
        /// The `metadata.uid` of the object as read; absent when an earlier write of the plan
        /// makes the object.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uid: Option<String>,
        /// The patch: `stringData` for the keys the apply fills in, the labels and annotations
        /// it sets, and the `resourceVersion` of the object as read.
        #[cfg_attr(feature = "openapi", schema(value_type = Object))]
        body: RawObject,
    },
    /// A `DELETE`, refused (`409`) unless the object still has this `uid` and, when given,
    /// `resourceVersion`.
    #[serde(rename_all = "camelCase")]
    Delete {
        /// The object's `metadata.uid`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uid: Option<String>,
        /// The object's `metadata.resourceVersion`; absent for an object whose status changes
        /// all the time, such as a Node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resource_version: Option<String>,
    },
    /// A server-side apply of an object that exists, as `field_manager`. A field another manager
    /// owns with another value fails the write with `409 Conflict` [k8s-ssa-conflicts], unless
    /// `take` lists it: then the apply is forced, and its body names the `resourceVersion` of the
    /// object as read, so it takes nothing the plan did not show.
    ///
    /// [k8s-ssa-conflicts]: https://kubernetes.io/docs/reference/using-api/server-side-apply/#conflicts
    #[serde(rename_all = "camelCase")]
    Apply {
        /// The `metadata.uid` of the object as read; absent when an earlier write of the plan
        /// makes the object, or for the ServiceAccount [`crate::DEFAULT_ACCOUNT`], which
        /// Kubernetes makes in each new namespace.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uid: Option<String>,
        /// The object, `apiVersion`, `kind` and `metadata` included.
        #[cfg_attr(feature = "openapi", schema(value_type = zeabur_model::object_schema::KubeObject))]
        body: RawObject,
        /// The field manager; `zeabur` when left out.
        #[serde(default, skip_serializing_if = "FieldManager::is_zeabur")]
        field_manager: FieldManager,
        /// The fields this write takes over from other managers, with the value each had.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        take: Vec<FieldConflict>,
    },
    /// An RFC 6902 JSON Patch of a Pod's `ephemeralcontainers` subresource that adds one
    /// container. Its first operation tests `metadata.uid`, so a pod replaced since the plan
    /// fails it.
    #[serde(rename_all = "camelCase")]
    EphemeralContainers {
        /// The operations.
        operations: Vec<PatchOperation>,
    },
}

/// The managers that own a field a write touches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = PlanFieldOwners))]
pub struct FieldOwners {
    /// The field.
    pub path: String,
    /// Its managers, sorted.
    pub managers: Vec<String>,
    /// The tools among them that write the field again, sorted.
    pub reappliers: Vec<crate::fields::Reapplier>,
}

/// One object a plan writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct PlannedObject {
    /// The object.
    pub target: Target,
    /// The object as it is, without `managedFields` and with Secret values redacted; absent
    /// when the write creates it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<zeabur_model::object_schema::KubeObject>))]
    pub before: Option<RawObject>,
    /// The object as it will be, the same way; absent when the write deletes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<zeabur_model::object_schema::KubeObject>))]
    pub after: Option<RawObject>,
    /// `before` as YAML, written as the object's YAML view writes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_yaml: Option<String>,
    /// `after` as YAML, the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_yaml: Option<String>,
    /// The fields that change.
    pub changes: Vec<FieldChange>,
    /// The fields the write takes from other managers, as the dry run answers
    /// ([`PlannedObject::answered`]).
    pub owners: Vec<FieldOwners>,
    /// The `resourceVersion` the plan was computed against; absent for a creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_version: Option<String>,
    /// The `uid` of the object the plan read, which tells an object from a later one of the same
    /// name; absent for a creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    /// The write.
    pub write: Write,
    /// For an object a `create` makes or an `edit` writes, the index of that change in the
    /// request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<usize>,
    /// What kube-apiserver warned about when the plan dry-ran the write, or a Pod the write
    /// starts, as the text of its `Warning` headers: Pod Security admission, a deprecated API, a
    /// `ValidatingAdmissionPolicy` that warns. Empty for a write the plan does not dry-run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The object as read, unredacted and with `managedFields`: for the dry run only, never sent;
    /// `None` for a creation.
    #[serde(skip)]
    #[cfg_attr(feature = "openapi", schema(ignore))]
    pub raw_before: Option<RawObject>,
    /// The write needs an earlier one made first, so the plan does not dry-run it; never sent.
    #[serde(skip)]
    #[cfg_attr(feature = "openapi", schema(ignore))]
    pub waits: bool,
    /// The Secret values the apply fills in; the write holds a stand-in for each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<Fill>,
    /// The plan did not read the object, so the dry run that gives `before`, `after` and
    /// `changes` ([`PlannedObject::answered`]) reads it first.
    #[serde(skip)]
    #[cfg_attr(feature = "openapi", schema(ignore))]
    pub after_from_dry_run: bool,
    /// For a template's upgrade: the fields another manager owns with another value than the
    /// template's. The write's `take` lists those it takes over; it leaves the others out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<FieldConflict>,
}

impl PlannedObject {
    /// The `apiVersion`s of the `managedFields` entries of `read` that are gone from `answer`
    /// ([`crate::fields::gone_versions`]): ask discovery which of them it still serves.
    ///
    /// # Errors
    ///
    /// `unreadable_object` when the `metadata` of either, or the fields of an entry, do not read.
    pub fn gone_versions(
        read: Option<&RawObject>,
        answer: &RawObject,
    ) -> Result<Vec<String>, crate::PlanError> {
        Ok(crate::fields::gone_versions(
            &managed_fields(read)?,
            &managed_fields(Some(answer))?,
        )?)
    }

    /// Takes the object before and after the write from kube-apiserver: `read` is the object as
    /// read (`None` for a create), `answer` the answer to a dry run of the write, with the
    /// server's defaults and the changes of admission. Both hold a Secret's keys without values,
    /// so a key the write sets ([`Write::set_keys`]) is compared as changed.
    ///
    /// The fields the write takes from other managers come from the `managedFields` of both
    /// ([`crate::fields::taken`]); `unserved` holds the versions of [`Self::gone_versions`] that
    /// discovery no longer serves. The write is refused when it takes a field from Helm, Argo CD
    /// or Flux, which would restore it.
    ///
    /// # Errors
    ///
    /// `field_managed_by_tool` when the write takes a field from a tool that reapplies it, and
    /// `unreadable_object` when the `metadata` of either, or the fields of an entry, do not read.
    #[expect(
        clippy::disallowed_methods,
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub fn answered(
        &mut self,
        read: Option<&RawObject>,
        answer: &RawObject,
        unserved: &[String],
    ) -> Result<(), crate::PlanError> {
        let owners = crate::fields::taken(
            &managed_fields(read)?,
            &managed_fields(Some(answer))?,
            unserved,
        )?;
        for owner in &owners {
            if let Some((manager, tool)) = owner
                .managers
                .iter()
                .find_map(|m| crate::fields::reapplying_tool(m).map(|tool| (m, tool)))
            {
                return Err(crate::PlanError {
                    managed_by: Some(tool),
                    change: self.change,
                    ..crate::plan::error(
                        crate::ErrorKind::Conflict,
                        "field_managed_by_tool",
                        format!(
                            "{} of {} {} is managed by {manager}, which would restore it; change \
                             it there instead.",
                            owner.path, self.target.kind, self.target.name
                        ),
                    )
                });
            }
        }
        self.owners = owners;
        let before = read.map(crate::plan::shown);
        let after = crate::plan::shown(answer);
        let mut compared = after.clone();
        if self.target.kind == "Secret"
            && let Some(data) = compared.get_mut("data").and_then(Value::as_object_mut)
        {
            let written = self.write.set_keys();
            for (key, value) in data.iter_mut() {
                if written.contains(key) {
                    *value = Value::String("(set)".to_owned());
                }
            }
        }
        self.changes = crate::rules::diff(before.as_ref(), &compared);
        self.before_yaml = crate::plan::yaml(before.as_ref());
        self.after_yaml = crate::plan::yaml(Some(&after));
        self.before = before;
        self.after = Some(after);
        Ok(())
    }
}

/// A random value: `bytes` random bytes, then encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Random {
    /// How many random bytes, 12 to 64.
    pub bytes: u8,
    /// How to encode them.
    pub encoding: RandomEncoding,
}

/// The encoding of a random value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum RandomEncoding {
    /// Unpadded base64url.
    Base64url,
    /// Lowercase hexadecimal.
    Hex,
}

/// What a plan stands in for in a write, which the apply fills in. The plan never holds it.
///
/// It is a value of a Secret's `stringData` that the server makes or reads as the person, or the
/// `uid` of an object an earlier write makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Fill {
    /// The value typed for a Secret key in the editor.
    EditedKey {
        /// Index of the change in the request.
        change: usize,
        /// Name of the key in that change.
        key: String,
    },
    /// The file contents from a secret keepFile change.
    KeptFile {
        /// Index in the request.
        change: usize,
    },
    /// The private key of a new Ed25519 key pair, under [`crate::SSH_PRIVATE_KEY`].
    DeployKey,
    /// The keys of an S3 destination, under the names the change gives.
    S3Keys(S3Keys),
    /// Values of another Secret of the project, under the same keys.
    SecretValues(SecretValues),
    /// The keys of an S3 destination as an AWS shared credentials file under `key`, the file
    /// Velero's AWS plugin reads.
    #[serde(rename_all = "camelCase")]
    S3CredentialsFile {
        /// The destination's name.
        destination: String,
        /// The `stringData` key.
        key: String,
    },
    /// New random values, by `stringData` key, as the change's `generate` asks.
    Random {
        /// How to make each value, by key.
        values: BTreeMap<String, Random>,
    },
    /// Values the server made or got that cannot be read again, such as a GitHub App's private key,
    /// under `keys`. They travel sealed together, bound to the object, the keys, the person and
    /// an expiry.
    #[serde(rename_all = "camelCase")]
    Sealed {
        /// The `stringData` keys.
        keys: Vec<String>,
        /// The sealed values.
        sealed: String,
    },
    /// The `uid` of the object the write names as its first owner, which an earlier write of the
    /// plan makes.
    OwnerUid,
}

/// The keys of an S3 destination a [`Fill`] copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct S3Keys {
    /// The destination's name.
    pub destination: String,
    /// The key the access key ID goes under.
    pub access_key_id: String,
    /// The key the secret access key goes under.
    pub secret_access_key: String,
}

/// What a plan writes in place of a value the apply fills in.
///
/// It is not empty: Kubernetes refuses a `kubernetes.io/ssh-auth` Secret with an empty
/// `ssh-privatekey` [k8s-ssh-auth], and the plan's dry run sends it.
///
/// [k8s-ssh-auth]: https://github.com/kubernetes/kubernetes/blob/v1.34.0/pkg/apis/core/validation/validation.go#L7407-L7411
pub const FILLED_AT_APPLY: &str = "(filled in at apply)";

impl Write {
    /// A creation of `body`. A template's object is created as `zeabur-catalog`, whose applies
    /// upgrade it.
    #[must_use]
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    pub fn create(body: Value) -> Self {
        let field_manager = crate::json::meta_of(&body)
            .is_ok_and(|meta| crate::owned::of_template(&meta))
            .then_some(FieldManager::Catalog);
        Self::Create {
            body,
            field_manager,
        }
    }

    /// A JSON Patch of the object that was read with `uid`. An object read without one gets an
    /// empty `uid`, which no object has, so the patch is refused.
    #[must_use]
    pub fn patch(uid: Option<&str>, operations: Vec<PatchOperation>) -> Self {
        Self::Patch {
            uid: uid.unwrap_or_default().to_owned(),
            operations,
        }
    }

    /// The keys of a Secret that the write sets, in `stringData` or in `data`.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's working object is a Value edited by JSON Patch"
    )]
    #[must_use]
    pub fn set_keys(&self) -> BTreeSet<String> {
        const MAPS: [&str; 2] = ["stringData", "data"];
        let mut keys = BTreeSet::new();
        match self {
            Self::Create { body, .. }
            | Self::MergePatch { body, .. }
            | Self::Apply { body, .. } => {
                for map in MAPS.iter().filter_map(|m| body.get(*m)?.as_object()) {
                    keys.extend(map.keys().cloned());
                }
            }
            Self::Patch { operations, .. } => {
                for op in operations {
                    let (path, value) = match op {
                        PatchOperation::Add(op) => (&op.path, &op.value),
                        PatchOperation::Replace(op) => (&op.path, &op.value),
                        PatchOperation::Remove(_)
                        | PatchOperation::Move(_)
                        | PatchOperation::Copy(_)
                        | PatchOperation::Test(_) => continue,
                    };
                    let mut tokens = path.tokens();
                    if !tokens
                        .next()
                        .is_some_and(|map| MAPS.contains(&&*map.decoded()))
                    {
                        continue;
                    }
                    match tokens.next() {
                        Some(key) => {
                            keys.insert(key.decoded().into_owned());
                        }
                        None => keys.extend(
                            value
                                .as_object()
                                .into_iter()
                                .flat_map(serde_json::Map::keys)
                                .cloned(),
                        ),
                    }
                }
            }
            Self::Delete { .. } | Self::EphemeralContainers { .. } => {}
        }
        keys
    }

    /// The value that a JSON Patch adds at `path`.
    #[expect(
        clippy::disallowed_types,
        reason = "a plan's write body is a Value edited in place"
    )]
    pub fn added_mut(&mut self, path: &str) -> Option<&mut Value> {
        let Self::Patch { operations, .. } = self else {
            return None;
        };
        operations.iter_mut().find_map(|op| {
            let PatchOperation::Add(op) = op else {
                return None;
            };
            (op.path == *path).then_some(&mut op.value)
        })
    }

    /// Sets `values` in the `stringData` of a create, a merge patch, an apply or the `add` of
    /// `/stringData` in a JSON Patch, where the apply fills in values; none when the write has no
    /// `stringData` map.
    #[expect(
        clippy::disallowed_methods,
        reason = "a plan's write body is a Value edited in place"
    )]
    pub fn set_string_data(
        &mut self,
        values: impl IntoIterator<Item = (String, String)>,
    ) -> Option<()> {
        let map = match self {
            Self::Create { body, .. }
            | Self::MergePatch { body, .. }
            | Self::Apply { body, .. } => body.get_mut("stringData")?.as_object_mut()?,
            Self::Patch { .. } => self.added_mut("/stringData")?.as_object_mut()?,
            Self::Delete { .. } | Self::EphemeralContainers { .. } => return None,
        };
        map.extend(values.into_iter().map(|(key, value)| (key, value.into())));
        Some(())
    }
}

/// Capabilities of one container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct ContainerCapabilities {
    /// The container.
    pub container: String,
    /// The capabilities, as the YAML names them (`CHOWN`).
    pub capabilities: Vec<String>,
}

/// Something a person should know before applying.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
#[cfg_attr(feature = "openapi", schema(as = PlanWarning))]
pub enum Warning {
    /// Restart these workloads to pick up a changed ConfigMap or Secret in environment
    /// variables or mounts that use `subPath` or `subPathExpr`.
    #[serde(rename_all = "camelCase")]
    RestartNeeded {
        /// The workloads.
        workloads: Vec<WorkloadRef>,
    },
    /// These workloads read a changed ConfigMap or Secret and ask Stakater Reloader to replace
    /// their pods when it changes, so Reloader restarts them after the apply.
    #[serde(rename_all = "camelCase")]
    ReloaderRestarts {
        /// The workloads.
        workloads: Vec<WorkloadRef>,
        /// Whether Reloader was seen running in the cluster; `false` when that could not be
        /// read with the person's rights.
        confirmed: bool,
    },
    /// A changed hostname was also listed for HTTPS; its certificate must be issued again for
    /// the new name.
    #[serde(rename_all = "camelCase")]
    TlsHostChanged {
        /// The route.
        route: String,
        /// The new hostname.
        hostname: String,
    },
    /// The new hostname is listed for HTTPS on an Ingress cert-manager watches: once applied,
    /// cert-manager asks this issuer for its certificate.
    #[serde(rename_all = "camelCase")]
    HttpsCertificate {
        /// The hostname.
        hostname: String,
        /// The `ClusterIssuer` or `Issuer` the Ingress names.
        issuer: String,
    },
    /// The template runs on some of the nodes' architectures only.
    #[serde(rename_all = "camelCase")]
    SomeNodes {
        /// The template's id.
        template: String,
        /// The architectures of nodes it does not run on.
        others: Vec<String>,
        /// Every pod spec of it selects nodes by `kubernetes.io/arch`. When false, its pods can
        /// go to nodes it does not run on.
        selected: bool,
    },
    /// The hostname is served with the person's own certificate, which nothing renews.
    #[serde(rename_all = "camelCase")]
    OwnCertificate {
        /// The hostname.
        hostname: String,
        /// When the certificate expires.
        not_after: Timestamp,
    },
    /// The issuer is set on the whole Ingress, so these other hostnames also get their
    /// certificates from it.
    #[serde(rename_all = "camelCase")]
    IssuerShared {
        /// The Ingress.
        route: String,
        /// The issuer.
        issuer: String,
        /// The other hostnames listed for HTTPS.
        hostnames: Vec<String>,
    },
    /// The new hostname is served over HTTP only.
    #[serde(rename_all = "camelCase")]
    HttpOnly {
        /// The hostname.
        hostname: String,
        /// Why.
        reason: HttpOnlyReason,
        /// The Ingress whose certificates come from elsewhere, for `certificatesElsewhere`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<String>,
    },
    /// The nodes could not be read, so a build limit was not checked against the largest node.
    NodeCapacityUnknown,
    /// The Gateways could not be read to check the route's hostname.
    GatewaysUnknown,
    /// Listing Builds or `BuildRuns` was refused, so a Build of the deleted service may stay.
    BuildsUnknown,
    /// The namespaces could not be read, so whether the cluster's own ones are marked is not
    /// known. The new project gets no `NetworkPolicy`.
    NetworkPolicyUnknown,
    /// Zeabur could not identify the controller or read its bindings.
    BuilderRoleUnknown,
    /// The person cannot grant the role to Builder.
    BuildsPermissionDenied,
    /// A rollback returns the pod template only; the ConfigMaps and Secrets the workload reads
    /// keep their current contents.
    #[serde(rename_all = "camelCase")]
    ConfigNotRolledBack {
        /// The workload.
        workload: WorkloadRef,
    },
    /// The claim's `StorageClass` could not be read, so whether it can grow is known only when
    /// kube-apiserver answers.
    #[serde(rename_all = "camelCase")]
    StorageClassUnknown {
        /// The claim.
        claim: String,
    },
    /// A new `ReadWriteOnce` claim is mounted by a workload with several pods, which can share
    /// it only while they run on one node.
    #[serde(rename_all = "camelCase")]
    ReadWriteOnceShared {
        /// The workload.
        workload: WorkloadRef,
    },
    /// A new `ReadWriteOncePod` claim is mounted by a workload with several pods, of which only
    /// one at a time can use it.
    #[serde(rename_all = "camelCase")]
    ReadWriteOncePodShared {
        /// The workload.
        workload: WorkloadRef,
    },
    /// The deleted object owns these objects, as far as the person could read them; the garbage
    /// collector deletes them after it [k8s-gc].
    ///
    /// [k8s-gc]: https://kubernetes.io/docs/concepts/architecture/garbage-collection/
    #[serde(rename_all = "camelCase")]
    DeletesDependents {
        /// The deleted object.
        target: ObjectName,
        /// What goes with it, owners before what they own.
        dependents: Vec<ObjectName>,
    },
    /// The deleted Pod belongs to a controller, which starts a new one in its place.
    #[serde(rename_all = "camelCase")]
    PodReplaced {
        /// The Pod.
        pod: String,
        /// Its controller.
        owner: ObjectName,
    },
    /// Deleting the claim may lose its data: what happens to its PersistentVolume is the volume's
    /// reclaim policy, `Delete` (the volume and its data go) or `Retain` (they stay until an
    /// administrator removes them) [k8s-reclaim].
    ///
    /// [k8s-reclaim]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#reclaiming
    #[serde(rename_all = "camelCase")]
    ClaimDataMayBeLost {
        /// The claim.
        claim: String,
        /// Its PersistentVolume; absent while the claim is not bound.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume: Option<String>,
        /// The volume's `persistentVolumeReclaimPolicy`; absent when it could not be read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reclaim_policy: Option<String>,
    },
    /// Deleting the service also deletes these objects: it made them and nothing else uses
    /// them, or the person chose them.
    #[serde(rename_all = "camelCase")]
    DeletesOwned {
        /// The deleted workload, database or object store.
        target: ObjectName,
        /// The objects, in the order they are deleted.
        objects: Vec<ObjectName>,
    },
    /// The deleted service uses or made this object, and it stays.
    #[serde(rename_all = "camelCase")]
    Stays {
        /// The object.
        object: ObjectName,
        /// Why.
        reason: KeptReason,
        /// The other workloads that use it, for `shared`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        workloads: Vec<WorkloadRef>,
        /// Its controller, or the object its `ownerReference` names, for `controlled`; the
        /// Ingress that stays, for `usedByRoute`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<ObjectName>,
        /// The tool that manages it, for `managed`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<zeabur_model::kernel::tool::Tool>,
        /// The other database that names it, for `usedByDatabase`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        database: Option<String>,
        /// The pods of no workload that use it, for `shared`: a pod made on its own, or one
        /// whose controller chain does not lead to a workload of the project.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pods: Vec<String>,
    },
    /// Some resources could not be listed, so objects Zeabur made for the deleted database
    /// may stay. `kubectl delete -l <label>` finds them.
    #[serde(rename_all = "camelCase")]
    MadeUnlisted {
        /// The label of what Zeabur made for the database, as `<key>=<value>`.
        label: String,
        /// The resources not listed, as `<plural>` or `<plural>.<group>`.
        resources: Vec<String>,
    },
    /// The person may not list claims, so what is deleted leaves these, which its pods mount.
    #[serde(rename_all = "camelCase")]
    ClaimsUnlisted {
        /// The deleted object.
        target: ObjectName,
        /// The claims that stay, by the names its pod templates give them.
        claims: Vec<String>,
    },
    /// These workloads still use the deleted object. Without a ConfigMap or Secret, their pods that
    /// start later fail to start. A claim in use stays until no pod uses it [k8s-in-use]. Without
    /// an object store or one of its access keys, they lose access to their files at once.
    ///
    /// [k8s-in-use]: https://kubernetes.io/docs/concepts/storage/persistent-volumes/#storage-object-in-use-protection
    #[serde(rename_all = "camelCase")]
    StillUsed {
        /// The deleted object.
        target: ObjectName,
        /// The workloads.
        workloads: Vec<WorkloadRef>,
    },
    /// These could not be read, so the plan can miss services that use the deleted object store or
    /// access key, and objects of the store that stay behind.
    #[serde(rename_all = "camelCase")]
    UsersUnread {
        /// The deleted object.
        target: ObjectName,
        /// Each kind that could not be listed, as `<plural>.<group>`, and each object that could
        /// not be read, as `<kind> <name>`.
        resources: Vec<String>,
        /// The other projects that the operator writes a deleted key to. Their services are not in
        /// the plan.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        projects: Vec<String>,
    },
    /// Deleting the NetworkPolicy opens traffic it held back: these services are no longer
    /// isolated, and these connections the project shows become allowed.
    #[serde(rename_all = "camelCase")]
    NetworkPolicyRemoved {
        /// The policy.
        policy: String,
        /// Services nothing limits reaching once it is gone.
        ingress_opened: Vec<WorkloadRef>,
        /// Services nothing limits sending once it is gone.
        egress_opened: Vec<WorkloadRef>,
        /// Connections it blocked or limited that become allowed.
        connections_opened: Vec<ConnectionRef>,
    },
    /// The plan adds this debug container to the pod. Kubernetes cannot remove an ephemeral
    /// container: it stays in the pod's spec, stopped once its shell exits, until the pod is
    /// replaced.
    #[serde(rename_all = "camelCase")]
    DebugContainerStays {
        /// The pod.
        pod: String,
        /// The debug container.
        container: String,
        /// The container whose processes it shares.
        target: String,
        /// Its image.
        image: String,
    },
    /// A debug container of Zeabur's still runs (or is starting) for this container; the
    /// terminal uses it, and nothing is written.
    #[serde(rename_all = "camelCase")]
    DebugContainerReused {
        /// The pod.
        pod: String,
        /// The debug container.
        container: String,
        /// The container whose processes it shares.
        target: String,
    },
    /// The person's credential lacks rights the plan needs: kube-apiserver will refuse it unless
    /// an administrator grants them (or the person acts as one).
    #[serde(rename_all = "camelCase")]
    RightsMissing {
        /// Each right, as kube-apiserver would name it in a refusal.
        rights: Vec<zeabur_model::kernel::denied::Denied>,
    },
    /// The plan creates a tools pod: what runs where, as whom, until when.
    #[serde(rename_all = "camelCase")]
    ToolsPod {
        /// Its namespace. kube-apiserver names the pod when it is created.
        namespace: String,
        /// Its image.
        image: String,
        /// Who `kubectl` and `helm` act as: the person's user name.
        person: String,
        /// When the credential written into the pod expires; `kubectl` is refused from then until
        /// a terminal opens again with a fresh one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_expires_at: Option<Timestamp>,
        /// The pod stops this long after it starts, whatever happens (`activeDeadlineSeconds`).
        deadline_seconds: i64,
        /// It is deleted this long after its last terminal closes.
        grace_seconds: i64,
    },
    /// The person's tools pod still runs; the terminal uses it, and nothing is written.
    #[serde(rename_all = "camelCase")]
    ToolsPodReused {
        /// Its namespace.
        namespace: String,
        /// Its name.
        pod: String,
    },
    /// The hostname moved to a route of its own: for its own certificate, or for a redirect or
    /// maintenance that would apply to every hostname of an `HTTPRoute`.
    #[serde(rename_all = "camelCase")]
    DomainMoved {
        /// The hostname.
        hostname: String,
        /// The route it leaves.
        from: ObjectName,
        /// Its new route.
        to: ObjectName,
    },
    /// The hostname was the route's last, so the route is deleted with it.
    #[serde(rename_all = "camelCase")]
    RouteDeleted {
        /// The route.
        route: ObjectName,
        /// The hostname.
        hostname: String,
    },
    /// Browsers keep a permanent redirect: after it stops, visitors who saw it still go to the
    /// other hostname until their browser forgets it.
    #[serde(rename_all = "camelCase")]
    PermanentRedirect {
        /// The hostname that redirects.
        hostname: String,
    },
    /// The `restricted` level removes these added capabilities: a program that needs one can fail.
    #[serde(rename_all = "camelCase")]
    RemovesCapabilities {
        /// The workload.
        workload: WorkloadRef,
        /// Its containers that lose a capability.
        containers: Vec<ContainerCapabilities>,
    },
    /// Anyone on the internet can connect to the port: no password of Zeabur's stands in front
    /// of it. For a data store, its own password is all that protects the data.
    #[serde(rename_all = "camelCase")]
    PublicPort {
        /// The workload.
        workload: WorkloadRef,
        /// The port on the internet.
        port: i32,
        /// Its protocol.
        protocol: TransportProtocol,
        /// What kind of data store the workload is, when it is one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data_store: Option<zeabur_model::DataStore>,
        /// `fail` for a data store, `warn` for any other service.
        health: zeabur_model::Health,
    },
    /// A NetworkPolicy isolates the workload's pods and admits nothing from the internet, so the
    /// new public port does not answer until a policy admits it (added by the API, which reads the
    /// project's policies).
    #[serde(rename_all = "camelCase")]
    PublicPortBlocked {
        /// The workload.
        workload: WorkloadRef,
        /// The port.
        port: i32,
        /// Its protocol.
        protocol: TransportProtocol,
        /// The policies that isolate its pods, by name.
        policies: Vec<String>,
    },
    /// The Ingress serves these hostnames over plain HTTP, so the password crosses the network
    /// readable on them.
    #[serde(rename_all = "camelCase")]
    PasswordOverHttp {
        /// The Ingress.
        route: String,
        /// Its hostnames without HTTPS.
        hostnames: Vec<String>,
    },
    /// The old pods stop also when the changed command does not work, so the service can be down
    /// until the command is changed back (added by the API, which knows the dry run's answer).
    #[serde(rename_all = "camelCase")]
    CommandUnproven {
        /// The workload.
        workload: WorkloadRef,
        /// Why the old pods do not wait.
        reason: CommandUnprovenReason,
    },
    /// The new task runs the service's image as it is now; a later change to the service's
    /// image does not reach the task.
    #[serde(rename_all = "camelCase")]
    TaskImageCopied {
        /// The service.
        from: WorkloadRef,
        /// The image.
        image: String,
    },
    /// The plan deletes the project's Namespace and everything in it: what goes, and what
    /// happens to the data of each volume.
    DeletesProject(crate::project_deletion::ProjectDeletion),
    /// The plan removes these objects' finalizers, so their controllers do not finish their
    /// cleanup: what they made outside the cluster, such as a backup in object storage or a
    /// cloud disk, may stay.
    #[serde(rename_all = "camelCase")]
    RemovesFinalizers {
        /// The objects, with the finalizers removed.
        objects: Vec<crate::project_deletion::HeldBy>,
    },
    /// Helm, Argo CD or Flux manages these objects of the deleted project: if the tool still
    /// deploys them, it creates them again after the deletion.
    #[serde(rename_all = "camelCase")]
    Recreated {
        /// The tool.
        tool: zeabur_model::kernel::tool::Tool,
        /// The objects.
        objects: Vec<ObjectName>,
    },
}

/// An object of the project, by kind and name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ObjectName {
    /// The kind.
    pub kind: String,
    /// The name.
    pub name: String,
}

impl ObjectName {
    pub(crate) fn of(kind: &str, name: &str) -> Self {
        Self {
            kind: kind.to_owned(),
            name: name.to_owned(),
        }
    }
}

/// A connection between two services of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ConnectionRef {
    /// The caller.
    pub from: WorkloadRef,
    /// The callee.
    pub to: WorkloadRef,
}

/// What a plan will do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// The objects it writes, in the order it writes them.
    pub objects: Vec<PlannedObject>,
    /// The workloads it affects, sorted.
    pub impact: Vec<WorkloadRef>,
    /// What to know before applying.
    pub warnings: Vec<Warning>,
}

/// Why an object a deleted service uses stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum KeptReason {
    /// Other workloads, or pods of no workload, use it too.
    Shared,
    /// The route also sends traffic to a backend that stays.
    RoutesElsewhere,
    /// Another object owns it (`ownerReferences`), such as a database operator's resource its
    /// Secrets.
    Controlled,
    /// Helm, Argo CD or Flux manages it.
    Managed,
    /// Only the service uses it, and the person did not choose to delete it with the service.
    NotSelected,
    /// Only the output repository matches.
    RepositoryOnly,
    /// Another database, or what Zeabur made for one, names it.
    UsedByDatabase,
    /// It is the certificate Secret of an Ingress that stays (`owner`), though the person chose
    /// to delete it.
    UsedByRoute,
}

/// Why the old pods do not wait until the changed command works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum CommandUnprovenReason {
    /// The workload's strategy stops them before the new ones run.
    StopsFirst,
    /// The container has no readiness probe, so a new pod counts as ready once it starts.
    NoReadinessProbe,
}

/// Why a new hostname gets no HTTPS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub enum HttpOnlyReason {
    /// The chart names no `ClusterIssuer` (`domains.clusterIssuer`) and the Ingress no issuer.
    NoIssuer,
    /// The Ingress lists certificates cert-manager does not issue; the new hostname has to be
    /// added where they are made.
    CertificatesElsewhere,
    /// The hostname is a wildcard, and the issuer is not known to answer DNS-01 challenges,
    /// the only ACME challenge for a wildcard.
    WildcardNeedsDns01,
}

/// The `managedFields` of `object`; none for `None`.
fn managed_fields(
    object: Option<&RawObject>,
) -> Result<
    Vec<k8s_openapi::apimachinery::pkg::apis::meta::v1::ManagedFieldsEntry>,
    crate::json::ReadError,
> {
    Ok(object
        .map(crate::json::meta_of)
        .transpose()?
        .and_then(|m| m.managed_fields)
        .unwrap_or_default())
}
