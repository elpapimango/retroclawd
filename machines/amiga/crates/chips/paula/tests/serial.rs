//! The UART: SERDAT, SERPER, SERDATR (fact Y10).
use paula::serial::Uart;

#[test]
fn serdatr_reads_rxd_high_with_nothing_connected() {
    let u = Uart::new();
    // TBE (bit 13), TSRE (bit 12) and RXD (bit 11) set, no overrun, no received data: the value PUAE reads idle
    assert_eq!(u.serdatr(), 0x3800);
}

#[test]
fn a_serial_byte_clears_tbe_after_the_period_the_serper_gives() {
    let mut u = Uart::new();
    u.write_serper(99);
    u.write_serdat(0x0141);
    // the byte went straight to the shift register: the buffer is empty again at once and the interrupt is requested
    assert!(u.take_tbe());
    assert_eq!(
        u.serdatr() & 0x3000,
        0x2000,
        "TBE set, TSRE clear while shifting"
    );
    // a second byte waits in the buffer
    u.write_serdat(0x0142);
    assert_eq!(u.serdatr() & 0x3000, 0x0000);
    assert!(!u.take_tbe());
    let mut clocks = 0;
    while u.serdatr() & 0x2000 == 0 {
        u.colour_clock();
        clocks += 1;
    }
    // ten bits (start, eight data, stop) of 100 clocks each
    assert_eq!(clocks, 1000);
    assert!(u.take_tbe(), "the buffer moved on");
    while u.serdatr() & 0x1000 == 0 {
        u.colour_clock();
        clocks += 1;
    }
    assert_eq!(clocks, 2000);
    assert_eq!(u.take_sent(), vec![0x41, 0x42]);
}

#[test]
fn nine_data_bits_take_eleven_bit_times() {
    let mut u = Uart::new();
    u.write_serper(0x8000 | 9);
    u.write_serdat(0x01FF);
    let mut clocks = 0;
    while u.serdatr() & 0x1000 == 0 {
        u.colour_clock();
        clocks += 1;
    }
    assert_eq!(clocks, 110);
}
