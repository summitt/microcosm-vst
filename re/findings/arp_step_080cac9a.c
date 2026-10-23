
// ==== FUN_080cac9a @ 080cac9a ====

/* WARNING: Globals starting with '_' overlap smaller symbols at the same address */

void FUN_080cac9a(int param_1,int param_2)

{
  char cVar1;
  float fVar2;
  int iVar3;
  undefined4 uVar4;
  float fVar5;
  int iVar6;
  uint uVar7;
  int iVar8;
  uint uVar9;
  bool bVar10;
  undefined4 uStack_60;
  float fStack_5c;
  int iStack_50;
  int iStack_4c;
  int iStack_48;
  int iStack_44;
  int iStack_40;
  int iStack_3c;
  int iStack_38;
  
  fVar2 = f_mul(*(float *)(DAT_080040fc + 8),7.0);
  iVar3 = f2i(fVar2);
  DAT_11801230 = iVar3 + 1;
  fVar2 = (float)FUN_11a01a26();
  bVar10 = f_lt(0.1,fVar2);
  if ((bVar10) && (DAT_118012cc != 0x437a0000)) {
    DAT_118012cc = 0x437a0000;
    FUN_080c0be8(&DAT_0800d078);
    FUN_080c0c28(&DAT_0800d078,0x46c35000);
  }
  else {
    fVar2 = (float)FUN_11a01a26(&DAT_08004780);
    bVar10 = f_lt(fVar2,0.1);
    if ((bVar10) && (DAT_118012cc != 0x40a00000)) {
      DAT_118012cc = 0x40a00000;
      FUN_080c0be8(&DAT_0800d078);
      FUN_080c0c28(&DAT_0800d078,0x46c35000);
    }
  }
  DAT_118012b0 = f_mul(DAT_0800d0b4,0.5);
  cVar1 = FUN_080cc030(&DAT_0800cdbc);
  if (cVar1 == '\x01') {
    FUN_080bb390(&DAT_08006450,1);
  }
  else {
    FUN_080bb390(&DAT_08006450,0);
  }
  DAT_1180127c = FUN_080d7490(&DAT_0800cdbc,param_2,DAT_11801230 + 1,0x3f800000);
  if (param_2 != 0) {
    uVar4 = FUN_080b7cd8(&DAT_08006450);
    *(undefined4 *)(&DAT_1190058c + DAT_1180127c * 4) = uVar4;
  }
  iVar3 = FUN_080c00f6(DAT_11b00968 - DAT_11801258);
  if (720000 < iVar3) {
    DAT_11801258 = DAT_11b00968;
  }
  if (param_2 != 0) {
    DAT_8c0001d8 = FUN_080b7aae(&DAT_08006450);
    DAT_11801284 = DAT_11801230;
    DAT_8c0001d4 = DAT_11b00968;
    DAT_11801290 = 0;
    if (DAT_11801250 != 0x472) {
      FUN_080b81b0(&DAT_08006640 + DAT_11801250 * 0x748);
    }
    fVar2 = DAT_118012b0;
    DAT_11801298 = '\0';
    fVar5 = f_div(DAT_118012b0,2.0);
    iVar3 = f2i(fVar5);
    iVar6 = f2i(fVar2);
    uVar7 = FUN_080e2d58(iVar3,iVar6);
    fVar2 = u2f(uVar7);
    DAT_118012b4 = f_div(fVar2,DAT_118012b0);
    iVar3 = f2i(DAT_118012b4);
    DAT_118012b8 = iVar3 + 1;
  }
  DAT_118012c8 = 0;
  if (DAT_1180127c == DAT_11801280) goto LAB_080cba4c;
  cVar1 = FUN_080cc010(&DAT_0800cdbc);
  if ((((cVar1 == '\0') || (iVar3 = FUN_080cc000(&DAT_0800cdbc), iVar3 != 0)) || (1 < DAT_11801284))
     || (param_2 != 0)) {
LAB_080cb13c:
    FUN_080c0bca(&DAT_0800d078,0);
  }
  else {
    uVar7 = FUN_080c00f6(DAT_11b00968 - DAT_8c0001d4,86400000,0);
    iVar3 = FUN_080dbdd6(&DAT_0800cdbc);
    fVar2 = u2f(uVar7);
    fVar5 = i2f(iVar3);
    bVar10 = f_lt(fVar5,fVar2);
    if (!bVar10) goto LAB_080cb13c;
    DAT_118012c8 = 1;
    iVar3 = FUN_080d6308(&DAT_0800cdbc);
    if (iVar3 == 0) {
      FUN_080c0bca(&DAT_0800d078,0,0);
    }
    else {
      DAT_8c0001d8 = FUN_080b7aae(&DAT_08006450);
      DAT_11801284 = DAT_11801230;
      DAT_8c0001d4 = DAT_11b00968;
      DAT_11801290 = 0;
      if (DAT_11801250 != 0x472) {
        FUN_080b81b0(&DAT_08006640 + DAT_11801250 * 0x748,DAT_8c0001d8);
      }
      DAT_11801298 = 0;
      FUN_080c0bca(&DAT_0800d078,1);
      fVar2 = DAT_118012b0;
      fVar5 = f_div(DAT_118012b0,2.0);
      iVar3 = f2i(fVar5);
      iVar6 = f2i(fVar2);
      uVar7 = FUN_080e2d58(iVar3,iVar6);
      fVar2 = u2f(uVar7);
      DAT_118012b4 = f_div(fVar2,DAT_118012b0);
      iVar3 = f2i(DAT_118012b4);
      DAT_118012b8 = iVar3 + 1;
      DAT_11801298 = '\0';
      FUN_080c65d6(&DAT_0800418c);
    }
  }
  cVar1 = FUN_080cc0d4(DAT_0800c068);
  if (cVar1 != '\0') {
    fVar2 = (float)FUN_080d594c(&DAT_0800cdbc);
    uVar7 = DAT_11b00968;
    uVar4 = DAT_08004128;
    iVar3 = f2i_b(fVar2);
    FUN_080c0632(uVar4,3,uVar7,iVar3);
    DAT_118012a0 = FUN_080e2d58(0x10,0x1f);
    _DAT_118012a4 = FUN_080e2d58(0x10,0x1f);
    uVar7 = FUN_080e2d58(0x37,0x46);
    fVar2 = u2f(uVar7);
    DAT_118012a8 = f_div(fVar2,100.0);
  }
  DAT_118012d4 = FUN_080e2d58(0x23,100);
  DAT_118012d8 = FUN_080e2d58(0,0x46);
  DAT_11801280 = DAT_1180127c;
  cVar1 = FUN_080cc0d4(DAT_0800c084);
  if ((cVar1 != '\0') && (DAT_11801298 == '\0')) {
    DAT_11801298 = '\x01';
    DAT_118012c4 = 0x3f000000;
    iVar3 = FUN_080d5988(&DAT_0800cdbc);
    fVar2 = i2f(iVar3);
    fVar2 = f_mul(fVar2,0.25);
    FUN_080bcd4a(&DAT_08006450,0,8,8,0,fVar2,DAT_118012c4,PTR_DAT_119004e4,&DAT_0800c090,0,1,0,0,0,1
                );
    DAT_118012c0 = DAT_11b00968;
  }
  if (DAT_11801298 == '\0') {
    if ((DAT_11801290 == 0) && (iVar3 = FUN_080bb0ce(&DAT_08006450,0,0xc), iVar3 != 0x472)) {
      _DAT_1180128c = DAT_11801288;
      DAT_11801288 = DAT_11801250;
      DAT_11801250 = FUN_080bb0ce(&DAT_08006450,0,0xc);
    }
    if ((DAT_11801250 == 0x472) || (DAT_11801290 != 0)) {
      DAT_11801290 = 0;
    }
    else {
      FUN_080bb696(&DAT_08006450,0);
      if ((param_2 == 0) && (DAT_11801284 < DAT_11801294 + -1)) {
        DAT_0800c03c = DAT_11801234;
        DAT_0800c040 = DAT_11801238;
      }
      else {
        DAT_0800c03c = 0;
        DAT_0800c040 = 0;
      }
      uVar4 = FUN_080bf2fe(&DAT_08006450,&DAT_08006640 + DAT_11801250 * 0x748,1);
      if (param_2 == 0) {
        FUN_080bc018(&DAT_08006450,DAT_11801250,1,uVar4);
        FUN_080b7f90(&DAT_08006640 + DAT_11801250 * 0x748,0);
        FUN_080c00f6(DAT_1180127c,DAT_11801230);
        DAT_118012d0 = FUN_8c041110();
        FUN_080b7fd0(&DAT_08006640 + DAT_11801250 * 0x748,DAT_118012d0);
      }
      else {
        FUN_080bc018(&DAT_08006450,DAT_11801250,1,uVar4);
        FUN_080b7f90(&DAT_08006640 + DAT_11801250 * 0x748,5);
        FUN_080b7de6(&DAT_08006640 + DAT_11801250 * 0x748,DAT_8c0001d8);
        DAT_118012d0 = 1;
      }
      bVar10 = false;
      if ((((DAT_0800c024 != '\0') || (DAT_0800c01a != '\0')) ||
          ((DAT_0800c018 != '\0' && (param_2 == 0)))) ||
         (((DAT_0800c023 != '\0' && (param_2 == 0)) || (DAT_0800c00c != '\0')))) {
        bVar10 = true;
      }
      if ((DAT_11801258 + DAT_11801254 < DAT_11b00968) && (bVar10)) {
        if (DAT_0800c024 == '\0') {
          if (DAT_0800c00c == '\0') {
            if (((DAT_0800c023 == '\0') || (DAT_11801284 == DAT_11801294)) || (param_2 != 0)) {
              uStack_60 = 0x3f800000;
              if ((DAT_0800c01a == '\0') || (DAT_0800c018 == '\0')) {
                if (DAT_0800c01a == '\0') {
                  if ((DAT_0800c018 != '\0') && (param_2 == 0)) {
                    uStack_60 = 0x40000000;
                  }
                }
                else {
                  uStack_60 = 0x3f000000;
                }
              }
              else {
                uStack_60 = 0x3f800000;
              }
              fVar2 = (float)FUN_080d594c(&DAT_0800cdbc);
              DAT_11801254 = f2i_b(fVar2);
              DAT_11801258 = DAT_11b00968;
              FUN_080bbe34(&DAT_08006450,DAT_11801250,uStack_60,0x40a00000,0,0);
            }
            else {
              fVar2 = (float)FUN_080d594c(&DAT_0800cdbc);
              iVar6 = f2i_b(fVar2);
              uVar4 = 500;
              iVar3 = (uint)(500 < iVar6) * 500 + (uint)(iVar6 < 0x1f5) * iVar6;
              DAT_11801254 = iVar3 + 0x14;
              fVar2 = i2f(DAT_11801254);
              FUN_080bbeb6(&DAT_08006450,0x40000000,fVar2,1,0x41a00000,iVar6,uVar4,iVar3);
              DAT_11801258 = DAT_11b00968;
            }
          }
          else {
            fVar2 = (float)FUN_080d594c(&DAT_0800cdbc);
            iVar6 = f2i_b(fVar2);
            uVar4 = 500;
            iVar3 = (uint)(500 < iVar6) * 500 + (uint)(iVar6 < 0x1f5) * iVar6;
            DAT_11801254 = iVar3 + 0x14;
            fVar2 = i2f(DAT_11801254);
            FUN_080bbeb6(&DAT_08006450,0x3f000000,fVar2,1,0x41a00000,iVar6,uVar4,iVar3);
            DAT_11801258 = DAT_11b00968;
          }
        }
        else {
          fVar2 = (float)FUN_080d594c(&DAT_0800cdbc);
          iVar8 = f2i_b(fVar2);
          iVar6 = DAT_11801250;
          uVar4 = 0xfa;
          iVar3 = (uint)(0xfa < iVar8) * 0xfa + (uint)(iVar8 < 0xfb) * iVar8;
          DAT_11801254 = iVar3 + 0x14;
          fVar2 = i2f(DAT_11801254);
          FUN_080bbe34(&DAT_08006450,iVar6,0x3f6411f1,fVar2,1,0x41a00000,iVar8,uVar4,iVar3);
          DAT_11801258 = DAT_11b00968;
        }
      }
      else {
        FUN_080bbe34(&DAT_08006450,DAT_11801250,0x3f800000,0x40a00000,0,0);
      }
      iVar3 = DAT_11801250;
      if (DAT_0800c021 != '\0') {
        iVar6 = f2i_b(DAT_118012b4);
        FUN_080bb1ae(&DAT_08006450,iVar3,iVar6);
        FUN_080bb696(&DAT_08006450,DAT_11801250,DAT_118012b8);
      }
      fVar2 = (float)FUN_11a01a26(&DAT_08004780);
      bVar10 = f_lt(0.1,fVar2);
      if ((bVar10) && (param_2 != 0)) {
        DAT_11801284 = DAT_11801284 + 1;
      }
      else {
        DAT_1180124c = (float)FUN_080d595c(&DAT_0800cdbc);
        uVar4 = FUN_080bb1e2(&DAT_08006450,DAT_11801250);
        FUN_080c0512(DAT_08004128,uVar4);
        FUN_080c05fe(DAT_08004128,DAT_11b00968);
        _DAT_119004e8 = FUN_080cc020(&DAT_0800cdbc);
        _DAT_119004e8 = _DAT_119004e8 & 0xff;
        if (DAT_11801250 < 0xc) {
          if (DAT_0800d0be == '\0') {
            iVar3 = FUN_080d5988(&DAT_0800cdbc);
            fVar2 = i2f(iVar3);
            DAT_1180124c = f_mul(fVar2,0.5);
            FUN_080bb696(&DAT_08006450,DAT_11801250,7);
          }
          else if (DAT_0800d0be == '\x01') {
            iVar3 = FUN_080d5988(&DAT_0800cdbc);
            fVar2 = i2f(iVar3);
            DAT_1180124c = f_mul(fVar2,0.5);
            FUN_080bb696(&DAT_08006450,DAT_11801250,3);
          }
          else if (DAT_0800d0be == '\x02') {
            iVar3 = FUN_080d5988(&DAT_0800cdbc);
            DAT_1180124c = i2f(iVar3);
            FUN_080bb696(&DAT_08006450,DAT_11801250,0);
          }
          else if (DAT_0800d0be == '\x03') {
            iVar3 = FUN_080d5988(&DAT_0800cdbc);
            fVar2 = i2f(iVar3);
            DAT_1180124c = f_mul(fVar2,0.5);
            FUN_080bb696(&DAT_08006450,DAT_11801250,0);
          }
          else if (DAT_0800d0be == '\x04') {
            iVar3 = FUN_080d5988(&DAT_0800cdbc);
            fVar2 = i2f(iVar3);
            DAT_1180124c = f_mul(fVar2,0.5);
            FUN_080bb696(&DAT_08006450,DAT_11801250,0);
          }
          else if (DAT_0800d0be == '\x05') {
            iVar3 = FUN_080d5988(&DAT_0800cdbc);
            fVar2 = i2f(iVar3);
            DAT_1180124c = f_mul(fVar2,0.25);
            FUN_080bb696(&DAT_08006450,DAT_11801250,0);
          }
          iVar3 = DAT_11801250;
          iVar6 = f2i_b(DAT_1180124c);
          FUN_080bb1ae(&DAT_08006450,iVar3,iVar6 + 400);
        }
        if (DAT_0800bda8 < DAT_11b00968) {
          iVar3 = FUN_080b7c20(&DAT_08006450);
          iVar6 = FUN_080cc040(&DAT_08006450);
          if (iVar3 < iVar6) {
            FUN_080ba2f0(&DAT_08006640 + DAT_11801250 * 0x748);
          }
        }
        FUN_080bc2f0(&DAT_08006450,DAT_11801250,0x3f800000);
      }
    }
    DAT_11801284 = DAT_11801284 + -1;
    if (DAT_11801284 == 0) {
      DAT_11801284 = DAT_11801294;
    }
  }
LAB_080cba4c:
  if (DAT_11801298 != '\0') {
    DAT_118012c4 = 0x3f800000;
    iVar3 = FUN_080d5988(&DAT_0800cdbc);
    fVar2 = i2f(iVar3);
    fVar2 = f_mul(fVar2,0.25);
    FUN_080bcd4a(&DAT_08006450,0,0xc,8,0,fVar2,DAT_118012c4,PTR_DAT_119004e4,&DAT_0800c090,0,1,0,0,0
                 ,0);
    DAT_11801250 = DAT_0800c0a4;
    uVar7 = FUN_080c00f6(DAT_11b00968 - DAT_118012c0,86400000);
    fVar2 = (float)FUN_080d595c(&DAT_0800cdbc);
    uVar9 = f2i_b(fVar2);
    if ((uVar9 < uVar7) && (DAT_0800c0a1 != '\0')) {
      DAT_11801298 = '\0';
      _DAT_118012bc = DAT_11b00968;
    }
  }
  FUN_080bbef6(&DAT_08006450,0,0xc);
  FUN_8c0411b2(*(undefined4 *)(DAT_08004104 + 8));
  FUN_8c041256();
  for (iStack_50 = 0; fVar2 = DAT_11801240, iStack_50 < 0xc; iStack_50 = iStack_50 + 1) {
    if (iStack_50 < 0xc) {
      fStack_5c = DAT_11801240;
      if (iStack_50 == DAT_11801250) {
        fVar5 = (float)FUN_11a01a26(&DAT_08004780);
        bVar10 = f_lt(fVar5,0.1);
        if (bVar10) {
          FUN_080bc2f0(&DAT_08006450,iStack_50,fVar2);
        }
        else {
          if (DAT_0800d0a0 != '\0') {
            fStack_5c = f_mul(DAT_0800d074,fVar2);
          }
          FUN_080bc2f0(&DAT_08006450,iStack_50,fStack_5c);
        }
      }
      else {
        FUN_080bc340(&DAT_08006450);
        fVar5 = (float)FUN_080cc0f2(0,0x3e800000);
        fVar2 = f_mul(fVar5,fVar2);
        FUN_080bc2f0(&DAT_08006450,iStack_50,fVar2);
      }
    }
  }
  DAT_118012dc = DAT_118012dc + 1;
  if (10 < DAT_118012dc) {
    for (iStack_4c = 0; iStack_4c < 0xc; iStack_4c = iStack_4c + 1) {
      fVar2 = (float)FUN_080d634e(&DAT_0800cdbc);
      fVar2 = f_mul(fVar2,0.8);
      FUN_080ba43a(&DAT_08006640 + iStack_4c * 0x748,fVar2);
    }
    DAT_118012dc = 0;
  }
  if (param_1 == 2) {
    fVar2 = u2f(DAT_118012d4);
    DAT_118012e0 = f_div(fVar2,100.0);
    fVar2 = u2f(DAT_118012d8);
    DAT_118012e4 = f_div(fVar2,100.0);
  }
  else if (param_1 == 3) {
    cVar1 = FUN_080c0428(DAT_08004128);
    if (cVar1 == '\0') {
      for (iStack_48 = 0; iStack_48 < 0xc; iStack_48 = iStack_48 + 1) {
        FUN_080b7e3a(&DAT_08006640 + iStack_48 * 0x748,1);
      }
      if (DAT_118012a0 < DAT_118012f8) {
        DAT_118012f8 = DAT_118012f8 + -1;
      }
      else if (DAT_118012f8 < DAT_118012a0) {
        DAT_118012f8 = DAT_118012f8 + 1;
      }
      for (iStack_44 = 0; iStack_44 < 0xc; iStack_44 = iStack_44 + 1) {
        FUN_080b7f50(&DAT_08006640 + iStack_44 * 0x748,DAT_118012f8);
      }
      DAT_118012e0 = DAT_118012a8;
    }
    else {
      for (iStack_40 = 0; iStack_40 < 0xc; iStack_40 = iStack_40 + 1) {
        FUN_080b7e3a(&DAT_08006640 + iStack_40 * 0x748,0);
      }
      cVar1 = FUN_080cc0d4(DAT_0800c058);
      if (cVar1 != '\0') {
        DAT_118012e0 = DAT_118012ac;
      }
    }
  }
  else {
    FUN_080d57f8(&DAT_0800cdbc);
    FUN_080c12dc((&DAT_080069d0)[DAT_11801250 * 0x1d2]);
    DAT_118012e0 = (float)FUN_080c0098(0,0x3f800000,0x3f4ccccd,0x3f733333);
    DAT_118012e4 = 0.0;
  }
  DAT_118012e8 = FUN_080cc0f2(DAT_118012e8,DAT_118012e0,0x3dc49ba6);
  DAT_118012ec = FUN_080cc0f2(DAT_118012ec,DAT_118012e4,0x3dc49ba6);
  DAT_118012f0 = DAT_118012f0 + 1;
  if (DAT_118012f0 == 3) {
    FUN_080bb97c(&DAT_08006450,DAT_118012e8);
    FUN_080bbac6(&DAT_08006450,DAT_11801250,DAT_118012ec);
    DAT_118012f0 = 0;
  }
  if (DAT_11801250 != 0x472) {
    for (iStack_3c = 0; iStack_3c < 0xc; iStack_3c = iStack_3c + 1) {
      (&DAT_8c00022c)[DAT_11801250] = DAT_118012e8;
    }
  }
  uVar4 = FUN_080bc340(&DAT_08006450,DAT_11801250);
  DAT_118012f4 = FUN_080cc0f2(DAT_118012f4,uVar4,0x3c23d70a);
  for (iStack_38 = 0; iStack_38 < 3; iStack_38 = iStack_38 + 1) {
    iVar3 = FUN_080c626c(&DAT_0800418c,DAT_8400455c,
                         (&DAT_8400455c)
                         [(uint)(5 < DAT_118012d0) * 5 + (uint)(DAT_118012d0 < 6) * DAT_118012d0],
                         DAT_11801240,DAT_118012d0,5);
    fVar2 = i2f(iVar3);
    (&DAT_0800d5f8)[iStack_38] = fVar2;
  }
  return;
}


