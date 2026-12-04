//! The Amiga machine plugin: profile, options and commands over the `amiga` crate. Linked into the program and answering the
//! host through `plugin_api::MachinePlugin`. Until the machine runs (plan task 13) it lists no profile.

use plugin_api::{
    FnPlugin, ListProfilesRequest, ListProfilesResponse, MachineCreateRequest, MachineCreateResponse,
    MachineInstanceCallRequest, MachineInstanceCallResponse, MachineInstanceHandle, MachinePlugin,
};

const PLUGIN_ID: &str = "retroclawd.amiga.machine";
const PLUGIN_VERSION: &str = build_info::version_tag!();

fn plugin_list_profiles(_req: ListProfilesRequest) -> Result<ListProfilesResponse, String> {
    Ok(ListProfilesResponse { profiles: Vec::new() })
}

fn plugin_create_instance(req: MachineCreateRequest) -> Result<MachineCreateResponse, String> {
    Err(format!("the Amiga machine is not ready yet (asked for {})", req.machine_id))
}

fn plugin_destroy_instance(_i: MachineInstanceHandle) -> Result<(), String> {
    Ok(())
}

fn plugin_instance_call(
    _i: MachineInstanceHandle,
    _req: MachineInstanceCallRequest,
) -> Result<MachineInstanceCallResponse, String> {
    Err("no such instance".into())
}

fn plugin_step(_i: MachineInstanceHandle) -> u32 {
    0
}

fn plugin_halted(_i: MachineInstanceHandle) -> bool {
    true
}

fn plugin_pc(_i: MachineInstanceHandle) -> u64 {
    0
}

static PLUGIN: FnPlugin = FnPlugin {
    id: PLUGIN_ID,
    version: PLUGIN_VERSION,
    list_profiles: plugin_list_profiles,
    create_instance: plugin_create_instance,
    destroy_instance: plugin_destroy_instance,
    instance_call: plugin_instance_call,
    step: plugin_step,
    halted: plugin_halted,
    pc: plugin_pc,
    step_frame: None,
};

/// The machines of this family, for the host to link in.
#[must_use]
pub fn plugin() -> &'static dyn MachinePlugin {
    &PLUGIN
}
