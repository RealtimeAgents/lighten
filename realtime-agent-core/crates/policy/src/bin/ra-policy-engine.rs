//! The process a policy's JavaScript runs in: started by the core, restricted by the system
//! before it reads anything, and killed by the core when it hangs or grows.

fn main() {
    ra_policy::helper::main()
}
