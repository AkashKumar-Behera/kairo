//! Puts Kairo in a Windows job object that kills every process in it when Kairo's last handle closes. Child
//! processes join the job automatically, so whisper-server, agy and the MCP servers agy starts cannot outlive Kairo,
//! even if Kairo crashes or is killed. Apps opened FOR the owner break away from the job (they are not helpers).

#[cfg(windows)]
pub fn kill_children_on_exit() {
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: plain Win32 calls on a job handle we own. The handle is deliberately leaked: it must live as long as
    // the process, and the OS closes it at exit, which is what triggers the kill.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        // BREAKAWAY_OK: apps Kairo opens for the owner are started with CREATE_BREAKAWAY_FROM_JOB (see
        // kairo_mcp_laptop::launch), so they are the owner's own and stay open when Kairo quits.
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok != 0 {
            AssignProcessToJobObject(job, GetCurrentProcess());
        }
    }
}

#[cfg(not(windows))]
pub fn kill_children_on_exit() {}
