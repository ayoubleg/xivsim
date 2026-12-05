// P1 Throttle: every player but the two spared ones gets Throttle; the healers must Esuna them before it expires.
// Source: tea_p1_seq.gd (P1). The Esuna order is the strat's (strat_value "esuna_queues", 02 §3.4 rule 12).

// P1:672-696
fn throttle() {
    let spared = this.throttle_spared;
    this.throttled = roles().filter(|k| !(k in spared));                                    // P1:673
    for role in this.throttled {                                                            // P1:675
        add_status(role, "throttle", p::THROTTLE_S);                                        // P1:676
    }
    // P1:677-682: one queue per healer, in Esuna order (LPDU: H1 self then the party list top to bottom,
    // H2 self then bottom to top); the first cleanse lands after the strat's reaction time.
    let plan = strat_value("esuna_plan", []);
    let queues = plan.queues;                                                               // P1:682
    let t_next = plan.first;                                                                // P1:683 `var t := 1.5`
    let planned = #{};                                                                      // P1:684
    for step in 0..p::ESUNA_STEPS {                                                         // P1:685
        for queue in queues {                                                               // P1:686
            for role in queue {                                                             // P1:687
                if role in this.throttled && !(role in planned) {                           // P1:688
                    planned[role] = true;                                                   // P1:689
                    after(t_next, "esuna", [role]);                                         // P1:690
                    break;                                                                  // P1:691
                }
            }
        }
        t_next += p::ESUNA_GCD;                                                             // P1:692
    }
    after(p::THROTTLE_S, "throttle_expired");                                               // P1:693
}

// P1:693-696 (timer body)
fn throttle_expired() {
    for role in this.throttled {                                                            // P1:694
        kill(role, t("tea-p1-death-throttle", #{ who: role_ref(role) }));                   // P1:695
    }
    this.throttled = [];                                                                    // P1:696
}

// P1:699-702
fn esuna(role) {
    if role in this.throttled {                                                             // P1:700
        let i = this.throttled.index_of(role);
        this.throttled.remove(i);                                                           // P1:701
        remove_status(role, "throttle");                                                    // P1:702
    }
}
